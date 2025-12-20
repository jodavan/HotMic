use egui::{Color32, FontFamily, FontId, Rounding, Stroke, Style, TextStyle, Visuals};

// Studio Monitor Color Palette
pub const BG_DARK: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);      // Deep charcoal
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x25, 0x25, 0x25);   // Panel background
pub const BG_HEADER: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);    // Header bar
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(0x00, 0xff, 0x88); // Signal present / LED on
pub const ACCENT_RED: Color32 = Color32::from_rgb(0xff, 0x44, 0x44);   // Muted / warning
pub const ACCENT_IDLE: Color32 = Color32::from_rgb(0x66, 0x66, 0x66);  // Standby / LED off
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xe0, 0xe0, 0xe0); // Warm white
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x88, 0x88, 0x88); // Muted text
pub const BORDER_DIM: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);   // Subtle borders

// VU Meter colors (gradient from green to yellow to red)
pub const VU_GREEN: Color32 = Color32::from_rgb(0x00, 0xcc, 0x66);
pub const VU_YELLOW: Color32 = Color32::from_rgb(0xff, 0xcc, 0x00);
pub const VU_RED: Color32 = Color32::from_rgb(0xff, 0x44, 0x44);

/// Configure egui with Studio Monitor theme
pub fn configure_style(ctx: &egui::Context) {
    let mut style = Style::default();

    // Dark theme visuals
    style.visuals = Visuals::dark();
    style.visuals.override_text_color = Some(TEXT_PRIMARY);
    style.visuals.panel_fill = BG_DARK;
    style.visuals.window_fill = BG_DARK;
    style.visuals.extreme_bg_color = BG_SURFACE;
    style.visuals.faint_bg_color = BG_SURFACE;

    // Widget styling
    style.visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_SECONDARY);
    style.visuals.widgets.noninteractive.rounding = Rounding::same(4.0);

    style.visuals.widgets.inactive.bg_fill = BG_SURFACE;
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    style.visuals.widgets.inactive.rounding = Rounding::same(4.0);

    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x35, 0x35, 0x35);
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, ACCENT_GREEN);
    style.visuals.widgets.hovered.rounding = Rounding::same(4.0);

    style.visuals.widgets.active.bg_fill = Color32::from_rgb(0x40, 0x40, 0x40);
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, ACCENT_GREEN);
    style.visuals.widgets.active.rounding = Rounding::same(4.0);

    // Selection color
    style.visuals.selection.bg_fill = ACCENT_GREEN.gamma_multiply(0.3);
    style.visuals.selection.stroke = Stroke::new(1.0, ACCENT_GREEN);

    // Window styling
    style.visuals.window_rounding = Rounding::same(8.0);
    style.visuals.window_stroke = Stroke::new(1.0, BORDER_DIM);

    // Spacing
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(16.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);

    // Text styles - use default fonts with adjusted sizes
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(16.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(13.0, FontFamily::Monospace),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );

    ctx.set_style(style);
}

/// Draw a section panel with header
pub fn section_panel(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(BG_SURFACE)
        .rounding(Rounding::same(6.0))
        .stroke(Stroke::new(1.0, BORDER_DIM))
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            // Section header
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(title)
                        .color(TEXT_SECONDARY)
                        .size(11.0)
                );
            });
            ui.add_space(8.0);
            add_contents(ui);
        });
}

/// Draw an LED indicator
pub fn led_indicator(ui: &mut egui::Ui, on: bool) -> egui::Response {
    let size = egui::vec2(12.0, 12.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = rect.center();
        let radius = 5.0;

        // LED glow effect
        if on {
            // Outer glow
            painter.circle_filled(center, radius + 2.0, ACCENT_GREEN.gamma_multiply(0.3));
            // Inner LED
            painter.circle_filled(center, radius, ACCENT_GREEN);
            // Highlight
            painter.circle_filled(center - egui::vec2(1.5, 1.5), radius * 0.3, Color32::WHITE.gamma_multiply(0.5));
        } else {
            // Dim LED
            painter.circle_filled(center, radius, ACCENT_IDLE);
            painter.circle_stroke(center, radius, Stroke::new(1.0, BORDER_DIM));
        }
    }

    response
}

/// Draw a VU meter bar
pub fn vu_meter(ui: &mut egui::Ui, level_db: f32, width: f32) {
    let height = 16.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();

        // Background
        painter.rect_filled(rect, Rounding::same(3.0), BG_DARK);
        painter.rect_stroke(rect, Rounding::same(3.0), Stroke::new(1.0, BORDER_DIM));

        // Calculate fill level (clamp between -60 and 0 dB)
        let normalized = ((level_db + 60.0) / 60.0).clamp(0.0, 1.0);
        let fill_width = (rect.width() - 4.0) * normalized;

        if fill_width > 0.0 {
            let fill_rect = egui::Rect::from_min_size(
                rect.min + egui::vec2(2.0, 2.0),
                egui::vec2(fill_width, rect.height() - 4.0),
            );

            // Color based on level
            let color = if level_db > -10.0 {
                VU_RED
            } else if level_db > -20.0 {
                VU_YELLOW
            } else {
                VU_GREEN
            };

            painter.rect_filled(fill_rect, Rounding::same(2.0), color);
        }

        // Draw tick marks
        for i in 1..6 {
            let x = rect.left() + (rect.width() * i as f32 / 6.0);
            painter.line_segment(
                [egui::pos2(x, rect.bottom() - 3.0), egui::pos2(x, rect.bottom() - 1.0)],
                Stroke::new(1.0, BORDER_DIM),
            );
        }
    }
}

/// Styled button (primary action)
pub fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let button = egui::Button::new(
        egui::RichText::new(text).color(BG_DARK)
    )
    .fill(ACCENT_GREEN)
    .rounding(Rounding::same(4.0));

    ui.add(button)
}

/// Styled button (secondary action)
pub fn secondary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let button = egui::Button::new(text)
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0, BORDER_DIM))
        .rounding(Rounding::same(4.0));

    ui.add(button)
}
