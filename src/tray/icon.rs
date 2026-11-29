use tray_icon::Icon;

/// Tray icon states
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconState {
    /// Monitoring, PTT not active (gray)
    Idle,
    /// PTT active, audio detected (green)
    Active,
    /// PTT active, no audio / muted (red)
    Muted,
    /// Monitoring disabled (gray with X)
    Disabled,
    /// Microphone could not be opened or failed (amber)
    Warning,
}

/// Color in RGBA
#[derive(Clone, Copy)]
struct Color {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

impl Color {
    fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    fn blend(&self, other: &Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        Color {
            r: (self.r as f32 * (1.0 - t) + other.r as f32 * t) as u8,
            g: (self.g as f32 * (1.0 - t) + other.g as f32 * t) as u8,
            b: (self.b as f32 * (1.0 - t) + other.b as f32 * t) as u8,
            a: (self.a as f32 * (1.0 - t) + other.a as f32 * t) as u8,
        }
    }

    fn with_alpha(&self, a: u8) -> Color {
        Color { r: self.r, g: self.g, b: self.b, a }
    }
}

/// Calculate signed distance from point to rounded rectangle
fn sdf_rounded_rect(x: f32, y: f32, cx: f32, cy: f32, half_w: f32, half_h: f32, r: f32) -> f32 {
    let dx = (x - cx).abs() - half_w + r;
    let dy = (y - cy).abs() - half_h + r;
    let d_outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let d_inside = dx.max(dy).min(0.0);
    d_outside + d_inside - r
}

/// Calculate signed distance from point to circle
fn sdf_circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 {
    ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - r
}

/// Calculate signed distance from point to line segment
fn sdf_line(x: f32, y: f32, x1: f32, y1: f32, x2: f32, y2: f32, thickness: f32) -> f32 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len_sq = dx * dx + dy * dy;

    let t = if len_sq > 0.0 {
        (((x - x1) * dx + (y - y1) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let proj_x = x1 + t * dx;
    let proj_y = y1 + t * dy;
    ((x - proj_x).powi(2) + (y - proj_y).powi(2)).sqrt() - thickness / 2.0
}

/// Create a high-quality microphone icon
fn create_mic_icon(base_color: Color, glow_color: Option<Color>, with_x: bool) -> Vec<u8> {
    let size = 32;
    let mut pixels = Vec::with_capacity(size * size * 4);

    let transparent = Color::rgba(0, 0, 0, 0);
    let cx = size as f32 / 2.0;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            // Microphone body (rounded rectangle)
            let mic_body = sdf_rounded_rect(fx, fy, cx, 12.0, 5.0, 8.0, 4.0);

            // Microphone grille dots
            let grille_dots = {
                let mut min_d = f32::MAX;
                for row in 0..3 {
                    for col in 0..2 {
                        let dot_x = cx - 2.0 + col as f32 * 4.0;
                        let dot_y = 8.0 + row as f32 * 4.0;
                        let d = sdf_circle(fx, fy, dot_x, dot_y, 1.0);
                        min_d = min_d.min(d);
                    }
                }
                min_d
            };

            // Stand arc (half circle at bottom of mic)
            let stand_arc = {
                let arc_d = sdf_circle(fx, fy, cx, 20.0, 8.0).abs() - 1.5;
                if fy < 20.0 { f32::MAX } else { arc_d }
            };

            // Stand pole
            let stand_pole = sdf_line(fx, fy, cx, 24.0, cx, 28.0, 2.0);

            // Stand base
            let stand_base = sdf_line(fx, fy, cx - 5.0, 28.0, cx + 5.0, 28.0, 2.0);

            // Combine stand elements
            let stand = stand_arc.min(stand_pole).min(stand_base);

            // Overall microphone shape
            let mic_outline = mic_body.min(stand);

            // X overlay for disabled state
            let x_mark = if with_x {
                let x1 = sdf_line(fx, fy, 6.0, 6.0, 26.0, 26.0, 3.0);
                let x2 = sdf_line(fx, fy, 26.0, 6.0, 6.0, 26.0, 3.0);
                x1.min(x2)
            } else {
                f32::MAX
            };

            // Calculate final color with anti-aliasing
            let mut color = transparent;

            // Glow effect (if present)
            if let Some(ref glow) = glow_color {
                let glow_dist = mic_outline;
                if glow_dist < 4.0 {
                    let alpha = ((4.0 - glow_dist) / 4.0 * 80.0) as u8;
                    color = glow.with_alpha(alpha);
                }
            }

            // Microphone body fill
            if mic_body < 1.0 {
                let alpha = ((1.0 - mic_body) * 255.0).min(255.0) as u8;
                let fill = base_color.with_alpha(alpha);
                color = color.blend(&fill, alpha as f32 / 255.0);
            }

            // Grille dots (darker)
            if grille_dots < 1.0 && mic_body < 0.0 {
                let alpha = ((1.0 - grille_dots) * 255.0).min(255.0) as u8;
                let dot_color = Color::rgba(
                    (base_color.r as f32 * 0.5) as u8,
                    (base_color.g as f32 * 0.5) as u8,
                    (base_color.b as f32 * 0.5) as u8,
                    alpha,
                );
                color = color.blend(&dot_color, alpha as f32 / 255.0);
            }

            // Stand
            if stand < 1.0 {
                let alpha = ((1.0 - stand) * 255.0).min(255.0) as u8;
                let stand_color = Color::rgba(
                    (base_color.r as f32 * 0.7) as u8,
                    (base_color.g as f32 * 0.7) as u8,
                    (base_color.b as f32 * 0.7) as u8,
                    alpha,
                );
                color = color.blend(&stand_color, alpha as f32 / 255.0);
            }

            // X mark (red)
            if x_mark < 1.0 {
                let alpha = ((1.0 - x_mark) * 255.0).min(255.0) as u8;
                let x_color = Color::rgba(220, 60, 60, alpha);
                color = color.blend(&x_color, alpha as f32 / 255.0);
            }

            pixels.push(color.r);
            pixels.push(color.g);
            pixels.push(color.b);
            pixels.push(color.a);
        }
    }

    pixels
}

/// Create an icon for the given state
pub fn create_icon(state: IconState) -> anyhow::Result<Icon> {
    let (base_color, glow_color, with_x) = match state {
        IconState::Idle => (
            Color::rgba(140, 140, 140, 255),
            None,
            false,
        ),
        IconState::Active => (
            Color::rgba(80, 220, 100, 255),
            Some(Color::rgba(0, 255, 136, 255)), // Green glow
            false,
        ),
        IconState::Muted => (
            Color::rgba(220, 80, 80, 255),
            Some(Color::rgba(255, 68, 68, 255)), // Red glow
            false,
        ),
        IconState::Disabled => (
            Color::rgba(100, 100, 100, 255),
            None,
            true,
        ),
        IconState::Warning => (
            Color::rgba(230, 160, 40, 255),
            Some(Color::rgba(255, 180, 0, 255)), // Amber glow
            false,
        ),
    };

    let pixels = create_mic_icon(base_color, glow_color, with_x);
    let icon = Icon::from_rgba(pixels, 32, 32)?;
    Ok(icon)
}

/// Get tooltip text for state
pub fn tooltip_for_state(state: IconState) -> &'static str {
    match state {
        IconState::Idle => "HotMic - Monitoring",
        IconState::Active => "HotMic - Audio OK",
        IconState::Muted => "HotMic - NO AUDIO!",
        IconState::Disabled => "HotMic - Disabled",
        IconState::Warning => "HotMic - Microphone unavailable",
    }
}

/// Get mic icon as RGBA pixels (32x32) for use in window icons
pub fn get_mic_icon_rgba() -> (Vec<u8>, u32, u32) {
    let base_color = Color::rgba(140, 140, 140, 255);
    let pixels = create_mic_icon(base_color, None, false);
    (pixels, 32, 32)
}
