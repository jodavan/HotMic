//! Settings dialog using egui (proper dark mode support)
//!
//! Note: winit/eframe only allows ONE EventLoop per process lifetime.
//! So we keep the window alive (hidden) and show/hide it instead of create/destroy.

use crate::audio::list_capture_devices;
use crate::config::AppConfig;
use crate::keyboard::{capturable_keyboard_vks, key_name, MOUSE_BUTTONS};
use crate::main_thread::{self, WM_APP_CONFIG_SAVED};
use crate::notification;
use crate::tray;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

/// Track if settings window thread has been spawned (only spawn once per process)
static WINDOW_THREAD_SPAWNED: AtomicBool = AtomicBool::new(false);

/// Channel to send show commands to the existing window
static SHOW_CHANNEL: Mutex<Option<mpsc::Sender<ShowCommand>>> = Mutex::new(None);

/// The window's egui context, so other threads can wake it after sending a command
static EGUI_CONTEXT: Mutex<Option<egui::Context>> = Mutex::new(None);

/// Window title used for FindWindow
const WINDOW_TITLE: &str = "HotMic Settings";

/// Commands to send to the settings window
#[derive(Clone)]
enum ShowCommand {
    Show(InitialTab, AppConfig),
    /// The tray changed monitoring; an open window follows it.
    Monitoring(bool),
}

/// Which tab to open initially
#[derive(Clone, Copy, PartialEq)]
pub enum InitialTab {
    Settings,
    About,
}

/// Show the egui settings window. Saved changes are sent on `saved` and the main thread is woken.
pub fn show_settings(config: AppConfig, saved: mpsc::Sender<AppConfig>) {
    show_settings_tab(config, saved, InitialTab::Settings);
}

/// Show the about tab directly
pub fn show_about(config: AppConfig, saved: mpsc::Sender<AppConfig>) {
    show_settings_tab(config, saved, InitialTab::About);
}

/// Keep an open Settings window's monitoring checkbox in step with the tray, so saving it
/// does not undo a tray change.
pub fn set_monitoring(enabled: bool) {
    if let Ok(guard) = SHOW_CHANNEL.lock() {
        if let Some(tx) = guard.as_ref() {
            let _ = tx.send(ShowCommand::Monitoring(enabled));
        }
    }
    // egui only runs update on a repaint, so wake it to show the new value now.
    if let Some(ctx) = EGUI_CONTEXT.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        ctx.request_repaint();
    }
}

fn show_settings_tab(config: AppConfig, saved: mpsc::Sender<AppConfig>, initial: InitialTab) {
    // If window thread already exists, send command to show it
    if WINDOW_THREAD_SPAWNED.load(Ordering::SeqCst) {
        if let Ok(guard) = SHOW_CHANNEL.lock() {
            if let Some(ref tx) = *guard {
                let _ = tx.send(ShowCommand::Show(initial, config));
                // Also try to focus the window via Windows API
                focus_existing_window();
            }
        }
        return;
    }

    // First time: spawn the window thread (will live for entire process)
    WINDOW_THREAD_SPAWNED.store(true, Ordering::SeqCst);

    // Create channel for communication
    let (tx, rx) = mpsc::channel::<ShowCommand>();
    {
        let mut guard = SHOW_CHANNEL.lock().unwrap();
        *guard = Some(tx);
    }

    std::thread::spawn(move || {
        use winit::platform::windows::EventLoopBuilderExtWindows;

        // Get mic icon for window
        let (icon_rgba, icon_width, icon_height) = tray::get_mic_icon_rgba();
        let icon = egui::IconData {
            rgba: icon_rgba,
            width: icon_width,
            height: icon_height,
        };

        // Calculate center of screen for initial position
        let (center_x, center_y) = unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            let win_w = 420;
            let win_h = 320;
            ((screen_w - win_w) / 2, (screen_h - win_h) / 2)
        };

        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([420.0, 320.0])
                .with_position([center_x as f32, center_y as f32])
                .with_resizable(false)
                .with_icon(Arc::new(icon)),
            event_loop_builder: Some(Box::new(|builder| {
                builder.with_any_thread(true);
            })),
            persist_window: false,
            ..Default::default()
        };

        let result = eframe::run_native(
            WINDOW_TITLE,
            options,
            Box::new(move |cc| {
                cc.egui_ctx.set_visuals(egui::Visuals::dark());
                *EGUI_CONTEXT.lock().unwrap_or_else(|p| p.into_inner()) = Some(cc.egui_ctx.clone());
                Ok(Box::new(SettingsApp::new(config, initial, rx, saved)))
            }),
        );

        if let Err(e) = result {
            log::error!("Settings window error: {}", e);
        }
    });
}

/// Focus the existing settings window if it exists
fn focus_existing_window() {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};

    unsafe {
        let title: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(std::iter::once(0)).collect();
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
            if !hwnd.is_invalid() {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

struct SettingsApp {
    config: AppConfig,
    devices: Vec<(String, String)>,
    selected_device_idx: usize,
    system_sounds: Vec<(String, String)>,
    active_tab: Tab,
    /// While capturing a hotkey: keys that were already down, which do not count until released
    capture: Option<Vec<PttKey>>,
    /// Where saved configurations go; the main thread owns and applies them
    saved: mpsc::Sender<AppConfig>,
    /// Channel to receive show commands
    command_rx: mpsc::Receiver<ShowCommand>,
    /// Whether window should be visible
    visible: bool,
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Hotkey,
    Detection,
    Notifications,
    System,
    About,
}

impl SettingsApp {
    fn new(
        config: AppConfig,
        initial: InitialTab,
        command_rx: mpsc::Receiver<ShowCommand>,
        saved: mpsc::Sender<AppConfig>,
    ) -> Self {
        let devices = list_capture_devices().unwrap_or_default();
        let selected_device_idx = if let Some(ref id) = config.audio_device_id {
            devices.iter().position(|(_, dev_id)| dev_id == id).map(|i| i + 1).unwrap_or(0)
        } else {
            0
        };
        let system_sounds = notification::list_system_sounds();
        let active_tab = match initial {
            InitialTab::Settings => Tab::Hotkey,
            InitialTab::About => Tab::About,
        };

        Self {
            config,
            devices,
            selected_device_idx,
            system_sounds,
            active_tab,
            capture: None,
            saved,
            command_rx,
            visible: true,
        }
    }

    /// Reload config and refresh UI state
    fn reload_config(&mut self, config: AppConfig, tab: InitialTab) {
        self.config = config;
        self.devices = list_capture_devices().unwrap_or_default();
        self.selected_device_idx = if let Some(ref id) = self.config.audio_device_id {
            self.devices.iter().position(|(_, dev_id)| dev_id == id).map(|i| i + 1).unwrap_or(0)
        } else {
            0
        };
        self.system_sounds = notification::list_system_sounds();
        self.active_tab = match tab {
            InitialTab::Settings => Tab::Hotkey,
            InitialTab::About => Tab::About,
        };
        self.capture = None;
    }

    fn save(&mut self) {
        // Update device
        self.config.audio_device_id = if self.selected_device_idx == 0 {
            None
        } else if self.selected_device_idx <= self.devices.len() {
            Some(self.devices[self.selected_device_idx - 1].1.clone())
        } else {
            None
        };

        if self.saved.send(self.config.clone()).is_err() {
            log::error!("Settings not applied: the main thread is no longer running");
            return;
        }
        main_thread::post(WM_APP_CONFIG_SAVED);
    }
}

impl eframe::App for SettingsApp {
    /// Disable egui memory persistence to avoid stale state when reopening
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Check for show commands from main thread
        while let Ok(cmd) = self.command_rx.try_recv() {
            match cmd {
                ShowCommand::Show(tab, config) => {
                    self.reload_config(config, tab);
                    self.visible = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                ShowCommand::Monitoring(enabled) => self.config.monitoring_enabled = enabled,
            }
        }

        // Handle close request - hide instead of closing (winit EventLoop limitation)
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save();
            self.visible = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            return;
        }

        // If not visible, just request low-frequency repaints to check for commands
        if !self.visible {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }

        // Handle hotkey capture polling
        if let Some(held) = &mut self.capture {
            let pointer_over_window = ctx.input(|i| i.pointer.hover_pos().is_some());
            if let Some(key) = next_captured_key(held, pressed_keys(), pointer_over_window) {
                self.config.hotkey.virtual_key = key.code;
                self.config.hotkey.is_mouse_button = key.is_mouse;
                self.config.hotkey.display_name = key_name(key.code, key.is_mouse);
                self.capture = None;
            }
            ctx.request_repaint();
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            // Tabs
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.active_tab, Tab::Hotkey, "Hotkey");
                ui.selectable_value(&mut self.active_tab, Tab::Detection, "Detection");
                ui.selectable_value(&mut self.active_tab, Tab::Notifications, "Notifications");
                ui.selectable_value(&mut self.active_tab, Tab::System, "System");
                ui.selectable_value(&mut self.active_tab, Tab::About, "About");
            });
            ui.separator();

            egui::ScrollArea::vertical().show(ui, |ui| {
                match self.active_tab {
                    Tab::Hotkey => self.render_hotkey_tab(ui),
                    Tab::Detection => self.render_detection_tab(ui),
                    Tab::Notifications => self.render_notifications_tab(ui),
                    Tab::System => self.render_system_tab(ui),
                    Tab::About => render_about_tab(ui),
                }
            });
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save();
    }
}

impl SettingsApp {
    fn render_hotkey_tab(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        egui::Grid::new("hotkey_grid")
            .num_columns(2)
            .spacing([20.0, 10.0])
            .show(ui, |ui| {
                ui.label("Push-to-Talk Key:");
                ui.horizontal(|ui| {
                    let display_text = if self.capture.is_some() {
                        "Press any key...".to_string()
                    } else {
                        self.config.hotkey.display_name.clone()
                    };
                    ui.add(egui::TextEdit::singleline(&mut display_text.clone())
                        .desired_width(150.0)
                        .interactive(false));
                    let btn_text = if self.capture.is_some() { "Cancel" } else { "Capture..." };
                    if ui.button(btn_text).clicked() {
                        self.capture = match self.capture {
                            Some(_) => None,
                            None => Some(pressed_keys()),
                        };
                    }
                });
                ui.end_row();

                ui.label("Microphone:");
                let current = if self.selected_device_idx == 0 {
                    "Default System Device".to_string()
                } else {
                    self.devices.get(self.selected_device_idx - 1)
                        .map(|(name, _)| name.clone())
                        .unwrap_or_default()
                };
                egui::ComboBox::from_id_salt("mic_combo")
                    .selected_text(current)
                    .width(250.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(self.selected_device_idx == 0, "Default System Device").clicked() {
                            self.selected_device_idx = 0;
                        }
                        for (i, (name, _)) in self.devices.iter().enumerate() {
                            if ui.selectable_label(self.selected_device_idx == i + 1, name).clicked() {
                                self.selected_device_idx = i + 1;
                            }
                        }
                    });
                ui.end_row();
            });
    }

    fn render_detection_tab(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label("Silence Threshold:");
            ui.add(egui::Slider::new(&mut self.config.detection.silence_threshold_db, -60.0..=-30.0).suffix(" dB"));
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label("Grace Period:");
            let mut grace_ms = self.config.detection.grace_period_ms as i32;
            if ui.add(egui::Slider::new(&mut grace_ms, 100..=1000).suffix(" ms")).changed() {
                self.config.detection.grace_period_ms = grace_ms as u64;
            }
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label("Silence Before Alert:");
            let mut silence_ms = self.config.detection.sustained_silence_ms as i32;
            if ui.add(egui::Slider::new(&mut silence_ms, 200..=3000).suffix(" ms")).changed() {
                self.config.detection.sustained_silence_ms = silence_ms as u64;
            }
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label("Cooldown:");
            let mut cooldown_sec = (self.config.detection.notification_cooldown_ms / 1000) as i32;
            if ui.add(egui::Slider::new(&mut cooldown_sec, 1..=30).suffix(" sec")).changed() {
                self.config.detection.notification_cooldown_ms = cooldown_sec as u64 * 1000;
            }
        });
    }

    fn render_notifications_tab(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.checkbox(&mut self.config.sound.enabled, "Enable sound notification");

        if self.config.sound.enabled {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                ui.radio_value(&mut self.config.sound.use_custom_file, false, "Windows sound");
            });

            if !self.config.sound.use_custom_file {
                ui.horizontal(|ui| {
                    ui.add_space(40.0);
                    let selected_name = self.config.sound.system_sound_path
                        .as_ref()
                        .and_then(|path| {
                            std::path::Path::new(path)
                                .file_stem()
                                .map(|n| n.to_string_lossy().to_string())
                        })
                        .unwrap_or_else(|| "Select a sound...".to_string());

                    egui::ComboBox::from_id_salt("sound_combo")
                        .selected_text(&selected_name)
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            ui.set_min_height(200.0);
                            for (name, path) in &self.system_sounds {
                                let is_selected = self.config.sound.system_sound_path
                                    .as_ref()
                                    .map(|p| p == path)
                                    .unwrap_or(false);
                                if ui.selectable_label(is_selected, name).clicked() {
                                    self.config.sound.system_sound_path = Some(path.clone());
                                }
                            }
                        });
                    if ui.button("Test").clicked() {
                        if let Some(ref path) = self.config.sound.system_sound_path {
                            let _ = notification::play_sound_file(path);
                        }
                    }
                });
            }

            ui.horizontal(|ui| {
                ui.add_space(20.0);
                ui.radio_value(&mut self.config.sound.use_custom_file, true, "Custom WAV file");
            });

            if self.config.sound.use_custom_file {
                ui.horizontal(|ui| {
                    ui.add_space(40.0);
                    let path_display = self.config.sound.custom_file_path
                        .as_ref()
                        .map(|p| {
                            std::path::Path::new(p)
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| p.clone())
                        })
                        .unwrap_or_else(|| "(none selected)".to_string());
                    ui.label(&path_display);
                    if ui.button("Browse...").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("WAV files", &["wav"])
                            .pick_file()
                        {
                            self.config.sound.custom_file_path = Some(path.to_string_lossy().to_string());
                        }
                    }
                    if self.config.sound.custom_file_path.is_some() {
                        if ui.button("Test").clicked() {
                            if let Some(ref path) = self.config.sound.custom_file_path {
                                let _ = notification::play_custom_sound(std::path::Path::new(path));
                            }
                        }
                    }
                });
            }
        }

        ui.add_space(15.0);
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.config.popup.enabled, "Enable popup notification");
            if self.config.popup.enabled && ui.button("Test").clicked() {
                notification::show_overlay_notification(self.config.popup.display_duration_ms);
            }
        });
        if self.config.popup.enabled {
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                ui.label("Show for:");
                let mut seconds = (self.config.popup.display_duration_ms / 1000) as i32;
                if ui.add(egui::Slider::new(&mut seconds, 1..=10).suffix(" sec")).changed() {
                    self.config.popup.display_duration_ms = seconds as u64 * 1000;
                }
            });
        }

        ui.add_space(15.0);
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.config.toast.enabled, "Enable toast notification");
            if self.config.toast.enabled && ui.button("Test").clicked() {
                std::thread::spawn(|| {
                    if let Err(e) = notification::show_mute_warning() {
                        log::error!("Failed to show test notification: {:#}", e);
                    }
                });
            }
        });
    }

    fn render_system_tab(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.checkbox(&mut self.config.monitoring_enabled, "Enable monitoring");
        ui.add_space(10.0);
        ui.checkbox(&mut self.config.start_with_windows, "Start with Windows");
    }
}

fn render_about_tab(ui: &mut egui::Ui) {
    ui.add_space(20.0);
    ui.vertical_centered(|ui| {
        ui.heading("HotMic");
        ui.add_space(5.0);
        ui.label(format!("v{}", env!("CARGO_PKG_VERSION")));
        ui.add_space(15.0);
        ui.label("PTT Mute Detector");
        ui.label("Never talk to yourself again!");
        ui.add_space(20.0);
        ui.separator();
        ui.add_space(10.0);
        ui.label("Detects when your push-to-talk key is pressed");
        ui.label("but your microphone is muted, and alerts you.");
    });
}

/// A key or mouse button as the PTT hook identifies it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PttKey {
    code: u32,
    is_mouse: bool,
}

const LEFT_MOUSE: PttKey = PttKey { code: 1, is_mouse: true };

/// Every key and mouse button currently down, read with GetAsyncKeyState.
fn pressed_keys() -> Vec<PttKey> {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    let down = |vk: u32| unsafe { GetAsyncKeyState(vk as i32) } < 0;

    let mut keys: Vec<PttKey> = MOUSE_BUTTONS
        .iter()
        .filter(|b| down(b.vk))
        .map(|b| PttKey { code: b.code, is_mouse: true })
        .collect();
    keys.extend(capturable_keyboard_vks().filter(|&vk| down(vk)).map(|vk| PttKey { code: vk, is_mouse: false }));
    keys
}

/// The first key pressed since capture started. Keys already down at the start count only
/// after release, and a left click inside the settings window is a click on its controls
/// (such as Cancel), never the hotkey.
fn next_captured_key(held: &mut Vec<PttKey>, pressed: Vec<PttKey>, pointer_over_window: bool) -> Option<PttKey> {
    held.retain(|k| pressed.contains(k));
    for key in pressed {
        if held.contains(&key) {
            continue;
        }
        if key == LEFT_MOUSE && pointer_over_window {
            held.push(key);
            continue;
        }
        return Some(key);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const F13: PttKey = PttKey { code: 0x7C, is_mouse: false };
    const MOUSE4: PttKey = PttKey { code: 4, is_mouse: true };

    #[test]
    fn left_click_on_the_window_is_not_captured() {
        let mut held = vec![];
        assert_eq!(next_captured_key(&mut held, vec![LEFT_MOUSE], true), None);
        assert_eq!(next_captured_key(&mut held, vec![LEFT_MOUSE, F13], true), Some(F13));
    }

    #[test]
    fn left_click_outside_the_window_is_captured() {
        let mut held = vec![];
        assert_eq!(next_captured_key(&mut held, vec![LEFT_MOUSE], false), Some(LEFT_MOUSE));
    }

    #[test]
    fn key_held_when_capture_starts_counts_only_after_release() {
        let mut held = vec![F13];
        assert_eq!(next_captured_key(&mut held, vec![F13], false), None);
        assert_eq!(next_captured_key(&mut held, vec![], false), None);
        assert_eq!(next_captured_key(&mut held, vec![F13], false), Some(F13));
    }

    #[test]
    fn mouse_button_is_captured_with_its_hook_code() {
        let mut held = vec![];
        assert_eq!(next_captured_key(&mut held, vec![MOUSE4], true), Some(MOUSE4));
    }
}
