//! Settings dialog using egui (proper dark mode support)
//!
//! winit allows one event loop per thread, and eframe reuses it so a window can be closed and
//! opened again on the same thread. One settings thread waits for show commands and opens the
//! window for each; while the window is closed the thread is blocked and costs nothing.

use crate::audio::list_capture_devices;
use crate::config::AppConfig;
use crate::keyboard::{capturable_keyboard_vks, key_name, MOUSE_BUTTONS};
use crate::main_thread::{self, WM_APP_CONFIG_SAVED};
use crate::notification;
use crate::tray;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, TranslateMessage, MSG,
    PM_NOREMOVE, WM_APP,
};

/// Channel to the settings thread; None until the first request or after the thread died
static SHOW_CHANNEL: Mutex<Option<mpsc::Sender<ShowCommand>>> = Mutex::new(None);

/// The open window's egui context, used to wake it when a command arrives while it is open
static EGUI_CONTEXT: Mutex<Option<egui::Context>> = Mutex::new(None);

/// The settings thread, woken with WM_APP_SHOW_SETTINGS when a show command is queued
static SETTINGS_THREAD_ID: AtomicU32 = AtomicU32::new(0);
const WM_APP_SHOW_SETTINGS: u32 = WM_APP + 10;

/// Window size; tall enough for the Notifications tab and the Save/Cancel row.
const WINDOW_SIZE: [f32; 2] = [440.0, 380.0];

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
    let mut channel = SHOW_CHANNEL.lock().unwrap_or_else(|p| p.into_inner());
    let command = ShowCommand::Show(initial, config);
    let command = match channel.as_ref().map(|tx| tx.send(command.clone())) {
        Some(Ok(())) => None,
        // No thread yet, or it stopped: start one
        _ => Some(command),
    };
    if let Some(command) = command {
        let tx = spawn_settings_thread(saved);
        if tx.send(command).is_err() {
            log::error!("Settings window thread did not start");
        }
        *channel = Some(tx);
    }
    drop(channel);

    let thread = SETTINGS_THREAD_ID.load(Ordering::SeqCst);
    if thread != 0 {
        if let Err(e) = unsafe { PostThreadMessageW(thread, WM_APP_SHOW_SETTINGS, WPARAM(0), LPARAM(0)) } {
            log::error!("Failed to wake the settings thread: {}", e);
        }
    }

    // If the window is already open, wake it to read the command and bring it forward.
    if let Some(ctx) = EGUI_CONTEXT.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        ctx.request_repaint();
        focus_existing_window();
    }
}

fn spawn_settings_thread(saved: mpsc::Sender<AppConfig>) -> mpsc::Sender<ShowCommand> {
    let (tx, rx) = mpsc::channel::<ShowCommand>();
    std::thread::spawn(move || {
        // Create this thread's message queue before publishing its id, so a wake-up is never lost.
        let mut msg = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);
        }
        SETTINGS_THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);

        while let Some(ShowCommand::Show(initial, config)) = wait_for_show(&rx) {
            let result = eframe::run_native(
                WINDOW_TITLE,
                window_options(),
                Box::new(|cc| {
                    cc.egui_ctx.set_visuals(egui::Visuals::dark());
                    *EGUI_CONTEXT.lock().unwrap_or_else(|p| p.into_inner()) = Some(cc.egui_ctx.clone());
                    Ok(Box::new(SettingsApp::new(config, initial, &rx, saved.clone())))
                }),
            );
            *EGUI_CONTEXT.lock().unwrap_or_else(|p| p.into_inner()) = None;
            // A failed start is logged; the next Settings click tries again.
            if let Err(e) = result {
                log::error!("Settings window error: {}", e);
            }
        }
    });
    tx
}

/// Wait for the next show command while dispatching this thread's messages. winit destroys a
/// closed window by posting it a message, so a thread that stopped dispatching would leave the
/// closed window on screen, frozen. Returns None when the channel or the queue has ended.
fn wait_for_show(rx: &mpsc::Receiver<ShowCommand>) -> Option<ShowCommand> {
    let mut msg = MSG::default();
    loop {
        match rx.try_recv() {
            // A closed window has no checkbox to update; the next Show carries the live config.
            Ok(ShowCommand::Monitoring(_)) => continue,
            Ok(command) => return Some(command),
            Err(mpsc::TryRecvError::Disconnected) => return None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        let result = unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) };
        if result.0 <= 0 {
            return None;
        }
        if msg.hwnd.is_invalid() && msg.message == WM_APP_SHOW_SETTINGS {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn window_options() -> eframe::NativeOptions {
    use winit::platform::windows::EventLoopBuilderExtWindows;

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
        ((screen_w - WINDOW_SIZE[0] as i32) / 2, (screen_h - WINDOW_SIZE[1] as i32) / 2)
    };

    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(WINDOW_SIZE)
            .with_position([center_x as f32, center_y as f32])
            .with_resizable(false)
            .with_icon(Arc::new(icon)),
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        persist_window: false,
        // run_native returns when the window closes, so it can be opened again
        run_and_return: true,
        ..Default::default()
    }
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

struct SettingsApp<'a> {
    config: AppConfig,
    devices: Vec<(String, String)>,
    selected_device_idx: usize,
    system_sounds: Vec<(String, String)>,
    active_tab: Tab,
    /// While capturing a hotkey: keys that were already down, which do not count until released
    capture: Option<Vec<PttKey>>,
    /// Where saved configurations go; the main thread owns and applies them
    saved: mpsc::Sender<AppConfig>,
    /// Show commands that arrive while the window is open
    command_rx: &'a mpsc::Receiver<ShowCommand>,
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Hotkey,
    Detection,
    Notifications,
    System,
    About,
}

impl<'a> SettingsApp<'a> {
    fn new(
        config: AppConfig,
        initial: InitialTab,
        command_rx: &'a mpsc::Receiver<ShowCommand>,
        saved: mpsc::Sender<AppConfig>,
    ) -> Self {
        let (devices, selected_device_idx) =
            device_choices(list_capture_devices().unwrap_or_default(), config.audio_device_id.as_deref());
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
        }
    }

    /// Reload config and refresh UI state
    fn reload_config(&mut self, config: AppConfig, tab: InitialTab) {
        self.config = config;
        (self.devices, self.selected_device_idx) =
            device_choices(list_capture_devices().unwrap_or_default(), self.config.audio_device_id.as_deref());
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

impl eframe::App for SettingsApp<'_> {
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
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                ShowCommand::Monitoring(enabled) => self.config.monitoring_enabled = enabled,
            }
        }

        // Handle hotkey capture polling
        if let Some(held) = &mut self.capture {
            let pointer_over_window = ctx.input(|i| i.pointer.hover_pos().is_some());
            let click_on_window = pointer_over_window.then(primary_button);
            if let Some(key) = next_captured_key(held, pressed_keys(), click_on_window) {
                self.config.hotkey.virtual_key = key.code;
                self.config.hotkey.is_mouse_button = key.is_mouse;
                self.config.hotkey.display_name = key_name(key.code, key.is_mouse);
                self.capture = None;
            }
            ctx.request_repaint();
        }

        egui::TopBottomPanel::bottom("save_cancel").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                // Closing the window, with Cancel or its close button, discards changes
                if ui.button("Cancel").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if ui.button("Save").clicked() {
                    self.save();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.add_space(6.0);
        });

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

}



impl SettingsApp<'_> {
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

/// The microphones Settings lists and the selected entry (0 is the default device). A saved
/// microphone that is not connected stays in the list and selected, so saving other changes
/// keeps it.
fn device_choices(mut devices: Vec<(String, String)>, saved: Option<&str>) -> (Vec<(String, String)>, usize) {
    let Some(id) = saved else { return (devices, 0) };
    if let Some(i) = devices.iter().position(|(_, dev_id)| dev_id == id) {
        return (devices, i + 1);
    }
    devices.push(("Saved microphone (not connected)".to_string(), id.to_string()));
    let selected = devices.len();
    (devices, selected)
}

/// A key or mouse button as the PTT hook identifies it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PttKey {
    code: u32,
    is_mouse: bool,
}

const LEFT_MOUSE: PttKey = PttKey { code: 1, is_mouse: true };
const RIGHT_MOUSE: PttKey = PttKey { code: 2, is_mouse: true };

/// The button that clicks controls. GetAsyncKeyState reports physical buttons, so with the
/// buttons swapped in Windows settings the clicking button is the physical right one.
fn primary_button() -> PttKey {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        RIGHT_MOUSE
    } else {
        LEFT_MOUSE
    }
}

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
/// after release. `click_on_window` is the primary button while the pointer is over the
/// settings window: that is a click on its controls (such as Cancel), never the hotkey.
fn next_captured_key(held: &mut Vec<PttKey>, pressed: Vec<PttKey>, click_on_window: Option<PttKey>) -> Option<PttKey> {
    held.retain(|k| pressed.contains(k));
    for key in pressed {
        if held.contains(&key) {
            continue;
        }
        if Some(key) == click_on_window {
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
        assert_eq!(next_captured_key(&mut held, vec![LEFT_MOUSE], Some(LEFT_MOUSE)), None);
        assert_eq!(next_captured_key(&mut held, vec![LEFT_MOUSE, F13], Some(LEFT_MOUSE)), Some(F13));
    }

    #[test]
    fn left_click_outside_the_window_is_captured() {
        let mut held = vec![];
        assert_eq!(next_captured_key(&mut held, vec![LEFT_MOUSE], None), Some(LEFT_MOUSE));
    }

    #[test]
    fn key_held_when_capture_starts_counts_only_after_release() {
        let mut held = vec![F13];
        assert_eq!(next_captured_key(&mut held, vec![F13], None), None);
        assert_eq!(next_captured_key(&mut held, vec![], None), None);
        assert_eq!(next_captured_key(&mut held, vec![F13], None), Some(F13));
    }

    #[test]
    fn mouse_button_is_captured_with_its_hook_code() {
        let mut held = vec![];
        assert_eq!(next_captured_key(&mut held, vec![MOUSE4], Some(LEFT_MOUSE)), Some(MOUSE4));
    }

    #[test]
    fn with_buttons_swapped_the_right_click_on_the_window_is_not_captured() {
        let mut held = vec![];
        assert_eq!(next_captured_key(&mut held, vec![RIGHT_MOUSE], Some(RIGHT_MOUSE)), None);
        assert_eq!(next_captured_key(&mut held, vec![LEFT_MOUSE], Some(RIGHT_MOUSE)), Some(LEFT_MOUSE));
    }

    fn mics() -> Vec<(String, String)> {
        vec![("Headset".to_string(), "id-a".to_string()), ("Webcam".to_string(), "id-b".to_string())]
    }

    #[test]
    fn connected_saved_microphone_is_selected() {
        let (list, selected) = device_choices(mics(), Some("id-b"));
        assert_eq!(list, mics());
        assert_eq!(selected, 2);
    }

    #[test]
    fn missing_saved_microphone_stays_selected() {
        let (list, selected) = device_choices(mics(), Some("id-gone"));
        assert_eq!(list.len(), 3);
        assert_eq!(list[2].1, "id-gone");
        assert_eq!(selected, 3);
    }

    #[test]
    fn no_saved_microphone_selects_default() {
        assert_eq!(device_choices(mics(), None).1, 0);
    }
}
