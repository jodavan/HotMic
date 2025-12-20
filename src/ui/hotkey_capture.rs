use crate::keyboard;
use crate::ui::theme::{self, *};

use eframe::egui;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use winit::platform::windows::EventLoopBuilderExtWindows;

#[cfg(target_os = "windows")]
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

/// Hotkey capture result
pub struct CapturedHotkey {
    pub virtual_key: u32,
    pub is_mouse: bool,
    pub display_name: String,
}

/// Hotkey capture window state
struct HotkeyCaptureApp {
    result_tx: mpsc::Sender<Option<CapturedHotkey>>,
    captured: Option<CapturedHotkey>,
    led_state: usize,
    last_led_update: Instant,
    confirmed: bool,
}

impl HotkeyCaptureApp {
    fn new(result_tx: mpsc::Sender<Option<CapturedHotkey>>) -> Self {
        Self {
            result_tx,
            captured: None,
            led_state: 0,
            last_led_update: Instant::now(),
            confirmed: false,
        }
    }
}

impl eframe::App for HotkeyCaptureApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        theme::configure_style(ctx);

        // Animate LED strip
        if self.captured.is_none() {
            ctx.request_repaint_after(Duration::from_millis(100));
            if self.last_led_update.elapsed() > Duration::from_millis(100) {
                self.led_state = (self.led_state + 1) % 8;
                self.last_led_update = Instant::now();
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_DARK))
            .show(ctx, |ui| {
                ui.add_space(8.0);

                // Header
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(
                        egui::RichText::new("SET PTT TRIGGER")
                            .size(14.0)
                            .color(TEXT_PRIMARY)
                            .strong()
                    );
                });

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(20.0);

                // LED strip
                ui.horizontal(|ui| {
                    ui.add_space(60.0);
                    for i in 0..8 {
                        let on = if self.captured.is_some() {
                            true // All on when captured
                        } else {
                            i == self.led_state // Scanning animation
                        };
                        draw_led(ui, on);
                        ui.add_space(8.0);
                    }
                });

                ui.add_space(20.0);

                // Status text
                ui.vertical_centered(|ui| {
                    if let Some(ref captured) = self.captured {
                        ui.label(
                            egui::RichText::new("CAPTURED")
                                .size(12.0)
                                .color(ACCENT_GREEN)
                        );
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(&captured.display_name)
                                .size(16.0)
                                .color(TEXT_PRIMARY)
                                .monospace()
                                .strong()
                        );
                    } else {
                        ui.label(
                            egui::RichText::new("WAITING FOR INPUT...")
                                .size(12.0)
                                .color(TEXT_SECONDARY)
                        );
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("Press any key or mouse button")
                                .size(13.0)
                                .color(TEXT_PRIMARY)
                        );
                    }
                });

                ui.add_space(24.0);

                // Buttons
                ui.vertical_centered(|ui| {
                    ui.horizontal(|ui| {
                        if self.captured.is_some() {
                            if theme::primary_button(ui, "OK").clicked() {
                                self.confirmed = true;
                                let _ = self.result_tx.send(self.captured.take());
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.add_space(12.0);
                            if theme::secondary_button(ui, "RETRY").clicked() {
                                self.captured = None;
                            }
                        } else {
                            if theme::secondary_button(ui, "CANCEL").clicked() {
                                let _ = self.result_tx.send(None);
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    });
                });
            });

        // Capture input using GetAsyncKeyState for ALL keys
        if self.captured.is_none() {
            // Check for Escape to cancel via egui
            ctx.input(|i| {
                for event in &i.events {
                    if let egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } = event {
                        let _ = self.result_tx.send(None);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }
                }

                // Check mouse buttons
                if i.pointer.button_pressed(egui::PointerButton::Extra1) {
                    self.captured = Some(CapturedHotkey {
                        virtual_key: 4,
                        is_mouse: true,
                        display_name: "Mouse 4 (Back)".to_string(),
                    });
                } else if i.pointer.button_pressed(egui::PointerButton::Extra2) {
                    self.captured = Some(CapturedHotkey {
                        virtual_key: 5,
                        is_mouse: true,
                        display_name: "Mouse 5 (Forward)".to_string(),
                    });
                }
            });

            // Poll all virtual keys using GetAsyncKeyState
            #[cfg(target_os = "windows")]
            if self.captured.is_none() {
                if let Some(vk) = detect_pressed_key() {
                    let name = keyboard::key_name(vk, false);
                    self.captured = Some(CapturedHotkey {
                        virtual_key: vk,
                        is_mouse: false,
                        display_name: name,
                    });
                }
            }

            // Request repaint to poll keys continuously
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !self.confirmed {
            let _ = self.result_tx.send(None);
        }
    }
}

/// Draw a single LED
fn draw_led(ui: &mut egui::Ui, on: bool) {
    let size = egui::vec2(16.0, 16.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = rect.center();
        let radius = 6.0;

        if on {
            painter.circle_filled(center, radius + 3.0, ACCENT_GREEN.gamma_multiply(0.3));
            painter.circle_filled(center, radius, ACCENT_GREEN);
            painter.circle_filled(center - egui::vec2(2.0, 2.0), radius * 0.3, egui::Color32::WHITE.gamma_multiply(0.6));
        } else {
            painter.circle_filled(center, radius, ACCENT_IDLE);
            painter.circle_stroke(center, radius, egui::Stroke::new(1.0, BORDER_DIM));
        }
    }
}

/// Detect any pressed key using Windows GetAsyncKeyState
/// Returns the virtual key code of the first pressed key found
#[cfg(target_os = "windows")]
fn detect_pressed_key() -> Option<u32> {
    unsafe {
        // Scan all virtual key codes (skip mouse buttons 1-6 and modifier-only keys)
        for vk in 7u32..=254 {
            // Skip modifier-only keys (Shift, Ctrl, Alt) - we want actual keys
            if matches!(vk, 0x10..=0x12) {
                continue;
            }

            let state = GetAsyncKeyState(vk as i32);
            // High bit set means key is currently down
            if (state as u16 & 0x8000) != 0 {
                return Some(vk);
            }
        }
    }
    None
}

/// Capture a hotkey from user input
/// Returns (virtual_key, is_mouse, display_name) or None if cancelled
pub fn capture_hotkey() -> Option<(u32, bool, String)> {
    let (tx, rx) = mpsc::channel();

    std::thread::spawn(move || {
        let mut options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([320.0, 200.0])
                .with_min_inner_size([320.0, 200.0])
                .with_resizable(false)
                .with_decorations(true)
                .with_transparent(false),
            ..Default::default()
        };

        // Allow running on non-main thread (required for Windows)
        #[cfg(target_os = "windows")]
        {
            options.event_loop_builder = Some(Box::new(|builder| {
                builder.with_any_thread(true);
            }));
        }

        if let Err(e) = eframe::run_native(
            "Set PTT Trigger",
            options,
            Box::new(|_cc| Ok(Box::new(HotkeyCaptureApp::new(tx)))),
        ) {
            log::error!("Failed to run hotkey capture: {}", e);
        }
    });

    // Wait for result
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok(Some(result)) => Some((result.virtual_key, result.is_mouse, result.display_name)),
        _ => None,
    }
}
