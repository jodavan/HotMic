use crate::audio::AudioCapture;
use crate::config::{self, AppConfig};
use crate::detection::{DetectionEngine, DetectionState};
use crate::keyboard;
use crate::notification;
use crate::tray::{self, IconState, MenuAction};
use crate::ui;

use anyhow::Result;
use muda::MenuEvent;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tray_icon::{TrayIcon, TrayIconBuilder};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, KillTimer, SetTimer, TranslateMessage, MSG,
};

/// How often detection runs while the PTT key is held.
const DETECTION_INTERVAL_MS: u32 = 25;

/// Application state
pub struct App {
    config: Arc<Mutex<AppConfig>>,
    audio: Option<AudioCapture>,
    detection: DetectionEngine,
    tray: Option<TrayIcon>,
    running: Arc<AtomicBool>,
    monitoring_enabled: Arc<AtomicBool>,
    last_ptt_state: bool,
    replaced_config_file: Option<PathBuf>,
    icon_state: Option<IconState>,
    /// Thread timer that drives detection while PTT is held; 0 when stopped.
    detection_timer: usize,
}

impl App {
    /// Create a new application instance
    pub fn new() -> Result<Self> {
        let config::LoadedConfig { config, replaced_file } = config::load_config()?;

        // Set up keyboard hook with configured PTT key
        keyboard::set_ptt_key(config.hotkey.virtual_key, config.hotkey.is_mouse_button);

        // Create detection engine with config
        let detection = DetectionEngine::new(
            config.detection.grace_period_ms,
            config.detection.sustained_silence_ms,
            config.detection.notification_cooldown_ms,
            config.detection.silence_threshold_db,
        );

        let monitoring_enabled = config.monitoring_enabled;

        Ok(Self {
            config: Arc::new(Mutex::new(config)),
            audio: None,
            detection,
            tray: None,
            running: Arc::new(AtomicBool::new(true)),
            monitoring_enabled: Arc::new(AtomicBool::new(monitoring_enabled)),
            last_ptt_state: false,
            replaced_config_file: replaced_file,
            icon_state: None,
            detection_timer: 0,
        })
    }

    /// Initialize and run the application
    pub fn run(&mut self) -> Result<()> {
        log::info!("Starting HotMic...");

        keyboard::set_main_thread();
        keyboard::sync_hooks(self.monitoring_enabled.load(Ordering::SeqCst))?;

        // Initialize audio capture
        self.init_audio()?;

        // Create tray icon
        self.init_tray()?;

        if let Some(aside) = &self.replaced_config_file {
            let message = format!("Your settings file could not be read and was reset. The old file was saved as {}.", aside.display());
            if let Err(e) = notification::show_toast("HotMic: settings reset", &message) {
                log::error!("Failed to show settings-reset notification: {}", e);
            }
        }

        // Run message loop
        self.message_loop()?;

        // Cleanup
        self.stop_detection_timer();
        keyboard::uninstall_hooks();
        log::info!("HotMic stopped");

        Ok(())
    }

    /// Initialize audio capture
    fn init_audio(&mut self) -> Result<()> {
        let device_id = {
            let config = self.config.lock().unwrap();
            config.audio_device_id.clone()
        };

        match AudioCapture::new(device_id.as_deref()) {
            Ok(capture) => {
                self.audio = Some(capture);
                log::info!("Audio capture initialized");
            }
            Err(e) => {
                log::error!("Failed to initialize audio capture: {}", e);
                // Continue without audio - will show warning in tray
            }
        }

        Ok(())
    }

    /// Initialize tray icon
    fn init_tray(&mut self) -> Result<()> {
        let monitoring = self.config.lock().unwrap().monitoring_enabled;

        let menu = tray::create_menu(monitoring)?;
        let state = if monitoring { IconState::Idle } else { IconState::Disabled };
        let icon = tray::create_icon(state)?;

        let tray = TrayIconBuilder::new()
            .with_tooltip(tray::tooltip_for_state(state))
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .build()?;

        self.tray = Some(tray);
        self.icon_state = Some(state);
        log::info!("Tray icon created");

        Ok(())
    }

    /// Update tray icon when its state changes
    fn update_tray_icon(&mut self, state: IconState) {
        if self.icon_state == Some(state) {
            return;
        }
        if let Some(tray) = &self.tray {
            if let Ok(icon) = tray::create_icon(state) {
                let _ = tray.set_icon(Some(icon));
                let _ = tray.set_tooltip(Some(tray::tooltip_for_state(state)));
                self.icon_state = Some(state);
            }
        }
    }

    /// Main message loop
    fn message_loop(&mut self) -> Result<()> {
        let menu_channel = MenuEvent::receiver();
        let mut msg = MSG::default();

        loop {
            let result = unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) };
            if result.0 == 0 {
                break;
            }
            if result.0 == -1 {
                anyhow::bail!("GetMessageW failed: {}", windows::core::Error::from_win32());
            }

            if msg.hwnd.is_invalid() && msg.message == keyboard::WM_APP_SYNC_HOOKS {
                if let Err(e) = keyboard::sync_hooks(self.monitoring_enabled.load(Ordering::SeqCst)) {
                    log::error!("Failed to update input hooks: {:#}", e);
                }
            } else {
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            while let Ok(event) = menu_channel.try_recv() {
                self.handle_menu_event(&event);
            }
            if !self.running.load(Ordering::SeqCst) {
                break;
            }

            self.process_detection();
        }

        Ok(())
    }

    fn start_detection_timer(&mut self) {
        if self.detection_timer == 0 {
            self.detection_timer = unsafe { SetTimer(HWND::default(), 0, DETECTION_INTERVAL_MS, None) };
            if self.detection_timer == 0 {
                log::error!("Failed to start detection timer: {}", windows::core::Error::from_win32());
            }
        }
    }

    fn stop_detection_timer(&mut self) {
        if self.detection_timer != 0 {
            if let Err(e) = unsafe { KillTimer(HWND::default(), self.detection_timer) } {
                log::error!("Failed to stop detection timer: {}", e);
            }
            self.detection_timer = 0;
        }
    }

    /// Process PTT state and audio detection
    fn process_detection(&mut self) {
        let monitoring = self.monitoring_enabled.load(Ordering::SeqCst);
        let ptt_pressed = monitoring && keyboard::is_ptt_pressed();

        // Handle PTT state changes
        if ptt_pressed != self.last_ptt_state {
            if ptt_pressed {
                self.detection.on_ptt_pressed();
                // Start audio capture
                if let Some(audio) = &self.audio {
                    let _ = audio.start();
                }
                self.start_detection_timer();
            } else {
                self.stop_detection_timer();
                self.detection.on_ptt_released();
                // Stop audio capture
                if let Some(audio) = &self.audio {
                    let _ = audio.stop();
                }
            }
            self.last_ptt_state = ptt_pressed;
        }

        if !ptt_pressed {
            self.update_tray_icon(if monitoring { IconState::Idle } else { IconState::Disabled });
            return;
        }

        // Read audio level and update detection
        let Some(audio) = &self.audio else { return };
        let Ok(level_db) = audio.read_level() else { return };
        let should_notify = self.detection.on_audio_level(level_db);

        let icon_state = match self.detection.state() {
            DetectionState::Speaking => IconState::Active,
            DetectionState::MutedDetected | DetectionState::Cooldown => IconState::Muted,
            _ => IconState::Idle,
        };
        self.update_tray_icon(icon_state);

        if should_notify {
            log::warn!("MUTE DETECTED! PTT pressed but audio level is {:.1} dB (silent). Showing notification...", level_db);
            let config = self.config.clone();
            // Off the main thread: it owns the low-level hooks, and Windows drops hooks that answer slowly.
            std::thread::spawn(move || show_mute_alert(&config));
        }
    }

    /// Handle menu events
    fn handle_menu_event(&mut self, event: &MenuEvent) {
        match tray::parse_menu_event(event) {
            MenuAction::ToggleMonitoring => {
                let enabled = !self.monitoring_enabled.load(Ordering::SeqCst);
                self.monitoring_enabled.store(enabled, Ordering::SeqCst);
                if let Err(e) = keyboard::sync_hooks(enabled) {
                    log::error!("Failed to update input hooks: {:#}", e);
                }

                // Update config
                if let Ok(mut config) = self.config.lock() {
                    config.monitoring_enabled = enabled;
                    if let Err(e) = config::save_config(&config) {
                        log::error!("Failed to save config: {:#}", e);
                    }
                }

                log::info!("Monitoring {}", if enabled { "enabled" } else { "disabled" });
            }
            MenuAction::Settings => {
                log::info!("Settings requested");
                let config = self.config.lock().unwrap().clone();
                ui::show_settings(config);
            }
            MenuAction::About => {
                log::info!("About requested");
                let config = self.config.lock().unwrap().clone();
                ui::show_about(config);
            }
            MenuAction::Exit => {
                log::info!("Exit requested");
                self.running.store(false, Ordering::SeqCst);
            }
            MenuAction::None => {}
        }
    }
}

fn show_mute_alert(config: &Mutex<AppConfig>) {
    // Reload config from file to get latest notification settings
    let (sound_config, popup_config) = {
        if let Ok(config::LoadedConfig { config: fresh_config, .. }) = config::load_config() {
            let mut config = config.lock().unwrap();
            config.sound = fresh_config.sound.clone();
            config.popup = fresh_config.popup.clone();
            (fresh_config.sound, fresh_config.popup)
        } else {
            let config = config.lock().unwrap();
            (config.sound.clone(), config.popup.clone())
        }
    };

    if let Err(e) = notification::play_notification_sound(&sound_config) {
        log::error!("Failed to play notification sound: {}", e);
    }

    // Show popup overlay (TOPMOST for fullscreen games)
    if popup_config.enabled {
        notification::show_overlay_notification(popup_config.display_duration_ms);
    }

    if let Err(e) = notification::show_mute_warning() {
        log::error!("Failed to show mute notification: {}", e);
    }
}
