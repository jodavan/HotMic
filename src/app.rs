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
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, TranslateMessage, MSG,
};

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
        })
    }

    /// Initialize and run the application
    pub fn run(&mut self) -> Result<()> {
        log::info!("Starting HotMic...");

        // Install keyboard/mouse hooks
        keyboard::install_hooks()?;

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
        let icon = tray::create_icon(IconState::Idle)?;

        let tray = TrayIconBuilder::new()
            .with_tooltip("HotMic - Monitoring")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .build()?;

        self.tray = Some(tray);
        log::info!("Tray icon created");

        Ok(())
    }

    /// Update tray icon based on current state
    fn update_tray_icon(&mut self, state: IconState) {
        if let Some(tray) = &self.tray {
            if let Ok(icon) = tray::create_icon(state) {
                let _ = tray.set_icon(Some(icon));
                let _ = tray.set_tooltip(Some(tray::tooltip_for_state(state)));
            }
        }
    }

    /// Main message loop
    fn message_loop(&mut self) -> Result<()> {
        let menu_channel = MenuEvent::receiver();

        loop {
            // Process Windows messages (required for hooks)
            unsafe {
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    // Check for menu events
                    if let Ok(event) = menu_channel.try_recv() {
                        self.handle_menu_event(&event);
                    }

                    // Check if we should exit
                    if !self.running.load(Ordering::SeqCst) {
                        break;
                    }

                    // Process PTT and audio
                    self.process_detection();

                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            if !self.running.load(Ordering::SeqCst) {
                break;
            }
        }

        Ok(())
    }

    /// Process PTT state and audio detection
    fn process_detection(&mut self) {
        if !self.monitoring_enabled.load(Ordering::SeqCst) {
            return;
        }

        let ptt_pressed = keyboard::is_ptt_pressed();

        // Handle PTT state changes
        if ptt_pressed != self.last_ptt_state {
            if ptt_pressed {
                self.detection.on_ptt_pressed();
                // Start audio capture
                if let Some(audio) = &self.audio {
                    let _ = audio.start();
                }
            } else {
                self.detection.on_ptt_released();
                // Stop audio capture
                if let Some(audio) = &self.audio {
                    let _ = audio.stop();
                }
            }
            self.last_ptt_state = ptt_pressed;
        }

        // Read audio level and update detection
        if ptt_pressed {
            if let Some(audio) = &self.audio {
                if let Ok(level_db) = audio.read_level() {
                    let should_notify = self.detection.on_audio_level(level_db);

                    // Update icon based on state
                    let icon_state = match self.detection.state() {
                        DetectionState::Idle => IconState::Idle,
                        DetectionState::Speaking => IconState::Active,
                        DetectionState::MutedDetected | DetectionState::Cooldown => IconState::Muted,
                        _ => IconState::Idle,
                    };
                    self.update_tray_icon(icon_state);

                    // Show notification if needed
                    if should_notify {
                        log::warn!("MUTE DETECTED! PTT pressed but audio level is {:.1} dB (silent). Showing notification...", level_db);

                        // Reload config from file to get latest notification settings
                        let (sound_config, popup_config) = {
                            if let Ok(config::LoadedConfig { config: fresh_config, .. }) = config::load_config() {
                                let mut config = self.config.lock().unwrap();
                                config.sound = fresh_config.sound.clone();
                                config.popup = fresh_config.popup.clone();
                                (fresh_config.sound, fresh_config.popup)
                            } else {
                                let config = self.config.lock().unwrap();
                                (config.sound.clone(), config.popup.clone())
                            }
                        };

                        // Play sound notification
                        if let Err(e) = notification::play_notification_sound(&sound_config) {
                            log::error!("Failed to play notification sound: {}", e);
                        }

                        // Show popup overlay (TOPMOST for fullscreen games)
                        if popup_config.enabled {
                            notification::show_overlay_notification(popup_config.display_duration_ms);
                        }

                        // Show toast notification (existing behavior)
                        if let Err(e) = notification::show_mute_warning() {
                            log::error!("Failed to show mute notification: {}", e);
                        }
                    }
                }
            }
        } else {
            // PTT not pressed - show idle icon
            let icon_state = if self.monitoring_enabled.load(Ordering::SeqCst) {
                IconState::Idle
            } else {
                IconState::Disabled
            };
            self.update_tray_icon(icon_state);
        }
    }

    /// Handle menu events
    fn handle_menu_event(&mut self, event: &MenuEvent) {
        match tray::parse_menu_event(event) {
            MenuAction::ToggleMonitoring => {
                let enabled = !self.monitoring_enabled.load(Ordering::SeqCst);
                self.monitoring_enabled.store(enabled, Ordering::SeqCst);

                // Update config
                if let Ok(mut config) = self.config.lock() {
                    config.monitoring_enabled = enabled;
                    if let Err(e) = config::save_config(&config) {
                        log::error!("Failed to save config: {:#}", e);
                    }
                }

                // Update icon
                let state = if enabled {
                    IconState::Idle
                } else {
                    IconState::Disabled
                };
                self.update_tray_icon(state);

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
