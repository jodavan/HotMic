mod dark_mode;
mod hotkey_capture;
mod settings_egui;
pub mod theme;

// Use the egui settings with proper dark mode
pub use settings_egui::{show_about, show_settings};
