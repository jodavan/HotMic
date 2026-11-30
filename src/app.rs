use crate::audio::AudioCapture;
use crate::config::{self, AppConfig, PopupConfig, SoundConfig, ToastConfig};
use crate::detection::{DetectionEngine, DetectionState};
use crate::keyboard;
use crate::main_thread::{self, WM_APP_CONFIG_SAVED, WM_APP_SYNC_HOOKS};
use crate::notification;
use crate::startup;
use crate::tray::{self, IconState, MenuAction};
use crate::ui;

use anyhow::Result;
use muda::{CheckMenuItem, MenuEvent};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Instant;
use tray_icon::{TrayIcon, TrayIconBuilder};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, KillTimer, SetTimer, TranslateMessage, MSG,
};

/// How often detection runs while the PTT key is held.
const DETECTION_INTERVAL_MS: u32 = 25;

/// Application state. The main thread owns the one live configuration; the settings
/// window edits a copy and sends it back to be applied and saved here.
pub struct App {
    config: AppConfig,
    audio: Option<AudioCapture>,
    detection: DetectionEngine,
    tray: Option<TrayIcon>,
    monitoring_item: Option<CheckMenuItem>,
    running: bool,
    last_ptt_state: bool,
    replaced_config_file: Option<PathBuf>,
    icon_state: Option<IconState>,
    /// Thread timer that drives detection while PTT is held; 0 when stopped.
    detection_timer: usize,
    settings_tx: mpsc::Sender<AppConfig>,
    settings_rx: mpsc::Receiver<AppConfig>,
}

impl App {
    /// Create a new application instance
    pub fn new() -> Result<Self> {
        let config::LoadedConfig { mut config, replaced_file } = config::load_config()?;
        // The name always follows the stored key, which is what the hook matches. Older
        // versions stored mouse names that did not match their codes.
        config.hotkey.display_name = keyboard::key_name(config.hotkey.virtual_key, config.hotkey.is_mouse_button);
        read_start_with_windows(&mut config);

        keyboard::set_ptt_key(config.hotkey.virtual_key, config.hotkey.is_mouse_button);
        let detection = DetectionEngine::new(&config.detection);
        let (settings_tx, settings_rx) = mpsc::channel();

        Ok(Self {
            config,
            audio: None,
            detection,
            tray: None,
            monitoring_item: None,
            running: true,
            last_ptt_state: false,
            replaced_config_file: replaced_file,
            icon_state: None,
            detection_timer: 0,
            settings_tx,
            settings_rx,
        })
    }

    /// Initialize and run the application
    pub fn run(&mut self) -> Result<()> {
        log::info!("Starting HotMic...");

        main_thread::register_current();
        keyboard::sync_hooks(self.config.monitoring_enabled)?;

        // Initialize audio capture
        self.init_audio();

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
        config::finish_background_saves();
        log::info!("HotMic stopped");

        Ok(())
    }

    /// Open capture on the configured device
    fn init_audio(&mut self) {
        match AudioCapture::new(self.config.audio_device_id.as_deref()) {
            Ok(capture) => {
                self.audio = Some(capture);
                log::info!("Audio capture initialized");
            }
            Err(e) => {
                log::error!("Failed to initialize audio capture: {}", e);
                // Continue without audio - will show warning in tray
            }
        }
    }

    /// Initialize tray icon
    fn init_tray(&mut self) -> Result<()> {
        let monitoring = self.config.monitoring_enabled;

        let (menu, monitoring_item) = tray::create_menu(monitoring)?;
        let state = self.idle_icon_state();
        let icon = tray::create_icon(state)?;

        let tray = TrayIconBuilder::new()
            .with_tooltip(tray::tooltip_for_state(state))
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .build()?;

        self.tray = Some(tray);
        self.monitoring_item = Some(monitoring_item);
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

            match (msg.hwnd.is_invalid(), msg.message) {
                (true, WM_APP_SYNC_HOOKS) => self.sync_hooks(),
                (true, WM_APP_CONFIG_SAVED) => {
                    while let Ok(config) = self.settings_rx.try_recv() {
                        self.apply_config(config);
                    }
                }
                _ => unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                },
            }

            while let Ok(event) = menu_channel.try_recv() {
                self.handle_menu_event(&event);
            }
            if !self.running {
                break;
            }

            self.process_detection();
        }

        Ok(())
    }

    fn sync_hooks(&self) {
        if let Err(e) = keyboard::sync_hooks(self.config.monitoring_enabled) {
            log::error!("Failed to update input hooks: {:#}", e);
        }
    }

    /// Make `config` the live configuration: apply every part of it to the running app, then save it.
    fn apply_config(&mut self, mut config: AppConfig) {
        let startup_changed = config.start_with_windows != self.config.start_with_windows;
        if startup_changed {
            if let Err(e) = startup::set_start_with_windows(config.start_with_windows) {
                log::error!("Failed to update Windows startup entry: {:#}", e);
                // Keep the last confirmed value; the read-back below can fail too.
                config.start_with_windows = self.config.start_with_windows;
            }
        }
        let device_changed = config.audio_device_id != self.config.audio_device_id;

        keyboard::set_ptt_key(config.hotkey.virtual_key, config.hotkey.is_mouse_button);
        self.detection.apply_config(&config.detection);
        self.config = config;
        if startup_changed {
            // Keep what Windows will actually do, also when the write failed.
            read_start_with_windows(&mut self.config);
        }

        if device_changed {
            self.release_ptt();
            self.audio = None;
            self.init_audio();
        }
        self.apply_monitoring();
        self.save_config();
        log::info!("Settings applied");
    }

    fn apply_monitoring(&mut self) {
        self.sync_hooks();
        if let Some(item) = &self.monitoring_item {
            item.set_checked(self.config.monitoring_enabled);
        }
        ui::set_monitoring(self.config.monitoring_enabled);
        self.process_detection();
    }

    /// Save on the background save thread: this thread owns the hooks and must not wait on the disk.
    fn save_config(&self) {
        config::save_config_in_background(self.config.clone());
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

    /// Icon while PTT is not held
    fn idle_icon_state(&self) -> IconState {
        if !self.config.monitoring_enabled {
            IconState::Disabled
        } else if self.audio.is_none() {
            IconState::Warning
        } else {
            IconState::Idle
        }
    }

    fn press_ptt(&mut self) {
        self.last_ptt_state = true;
        if self.audio.is_none() {
            // Reopen after a failure; a microphone may have been plugged back in.
            self.init_audio();
        }
        let Some(audio) = &self.audio else {
            self.update_tray_icon(IconState::Warning);
            return;
        };
        if let Err(e) = audio.start() {
            self.audio_failed(e);
            return;
        }
        self.detection.on_ptt_pressed(Instant::now());
        self.start_detection_timer();
    }

    /// Stop detection for this press and drop the capture; the next press reopens it.
    fn audio_failed(&mut self, error: anyhow::Error) {
        log::error!("Microphone capture failed: {:#}", error);
        self.stop_detection_timer();
        self.detection.on_ptt_released();
        self.audio = None;
        self.update_tray_icon(IconState::Warning);
    }

    fn release_ptt(&mut self) {
        if !self.last_ptt_state {
            return;
        }
        self.stop_detection_timer();
        self.detection.on_ptt_released();
        if let Some(Err(e)) = self.audio.as_ref().map(|audio| audio.stop()) {
            // A capture that failed to stop still counts as started; drop it so the next
            // press opens a fresh one.
            log::error!("Failed to stop microphone capture: {:#}", e);
            self.audio = None;
        }
        self.last_ptt_state = false;
    }

    /// Process PTT state and audio detection
    fn process_detection(&mut self) {
        let monitoring = self.config.monitoring_enabled;
        let ptt_pressed = monitoring && keyboard::is_ptt_pressed();

        if ptt_pressed != self.last_ptt_state {
            if ptt_pressed {
                self.press_ptt();
            } else {
                self.release_ptt();
            }
        }

        if !ptt_pressed {
            self.update_tray_icon(self.idle_icon_state());
            return;
        }

        // Read audio level and update detection
        if self.detection_timer == 0 {
            return; // detection stopped for this press
        }
        let Some(audio) = &self.audio else { return };
        let level_db = match audio.read_level() {
            Ok(Some(level_db)) => level_db,
            Ok(None) => return,
            Err(e) => return self.audio_failed(e),
        };
        let should_notify = self.detection.on_audio_level(level_db, Instant::now());

        let icon_state = match self.detection.state() {
            DetectionState::Speaking => IconState::Active,
            DetectionState::MutedDetected => IconState::Muted,
            _ => IconState::Idle,
        };
        self.update_tray_icon(icon_state);

        if should_notify {
            log::warn!("MUTE DETECTED! PTT pressed but audio level is {:.1} dB (silent). Showing notification...", level_db);
            let sound = self.config.sound.clone();
            let popup = self.config.popup.clone();
            let toast = self.config.toast.clone();
            // Off the main thread: it owns the low-level hooks, and Windows drops hooks that answer slowly.
            std::thread::spawn(move || show_mute_alert(&sound, &popup, &toast));
        }
    }

    /// Handle menu events
    fn handle_menu_event(&mut self, event: &MenuEvent) {
        match tray::parse_menu_event(event) {
            MenuAction::ToggleMonitoring => {
                self.config.monitoring_enabled = !self.config.monitoring_enabled;
                self.apply_monitoring();
                self.save_config();
                log::info!("Monitoring {}", if self.config.monitoring_enabled { "enabled" } else { "disabled" });
            }
            MenuAction::Settings => {
                log::info!("Settings requested");
                read_start_with_windows(&mut self.config);
                ui::show_settings(self.config.clone(), self.settings_tx.clone());
            }
            MenuAction::About => {
                log::info!("About requested");
                read_start_with_windows(&mut self.config);
                ui::show_about(self.config.clone(), self.settings_tx.clone());
            }
            MenuAction::Exit => {
                log::info!("Exit requested");
                self.running = false;
            }
            MenuAction::None => {}
        }
    }
}

fn show_mute_alert(sound: &SoundConfig, popup: &PopupConfig, toast: &ToastConfig) {
    if let Err(e) = notification::play_notification_sound(sound) {
        log::error!("Failed to play notification sound: {}", e);
    }

    // Show popup overlay (TOPMOST for fullscreen games)
    if popup.enabled {
        notification::show_overlay_notification(popup.display_duration_ms);
    }

    if toast.enabled {
        if let Err(e) = notification::show_mute_warning() {
            log::error!("Failed to show mute notification: {:#}", e);
        }
    }
}

/// The Run key, not the file, decides whether Windows starts HotMic.
fn read_start_with_windows(config: &mut AppConfig) {
    match startup::starts_with_windows() {
        Ok(enabled) => config.start_with_windows = enabled,
        Err(e) => log::error!("{:#}", e),
    }
}
