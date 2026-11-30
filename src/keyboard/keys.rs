//! The one mapping between PTT key codes, Windows virtual keys and display names.
//!
//! Keyboard keys are stored as their virtual-key code. Mouse buttons are stored as a button
//! number (with `is_mouse_button`), which is what the mouse hook reports.

/// A mouse button the PTT hook can match.
pub struct MouseButton {
    /// Button number stored in the config and reported by the mouse hook.
    pub code: u32,
    /// Windows virtual key, for `GetAsyncKeyState`.
    pub vk: u32,
    pub name: &'static str,
}

pub const MOUSE_BUTTONS: [MouseButton; 5] = [
    MouseButton { code: 1, vk: 0x01, name: "Left Mouse" },
    MouseButton { code: 2, vk: 0x02, name: "Right Mouse" },
    MouseButton { code: 3, vk: 0x04, name: "Middle Mouse" },
    MouseButton { code: 4, vk: 0x05, name: "Mouse 4 (Back)" },
    MouseButton { code: 5, vk: 0x06, name: "Mouse 5 (Forward)" },
];

/// Virtual keys the capture scans: Ctrl+Break (0x03) and 0x08-0xFE. The low-level keyboard
/// hook reports left/right-specific codes, so the generic Shift, Ctrl and Alt codes
/// (0x10-0x12) are left out: a key captured as one of them could never match. Mouse virtual
/// keys are covered by `MOUSE_BUTTONS`.
pub fn capturable_keyboard_vks() -> impl Iterator<Item = u32> {
    std::iter::once(0x03).chain((0x08u32..=0xFE).filter(|vk| !matches!(vk, 0x10..=0x12 | 0xE7)))
}

/// Get human-readable name for a PTT key
pub fn key_name(code: u32, is_mouse: bool) -> String {
    if is_mouse {
        return MOUSE_BUTTONS
            .iter()
            .find(|b| b.code == code)
            .map(|b| b.name.to_string())
            .unwrap_or_else(|| format!("Mouse {}", code));
    }

    match code {
        0x03 => "Ctrl+Break".to_string(),
        0x08 => "Backspace".to_string(),
        0x09 => "Tab".to_string(),
        0x0D => "Enter".to_string(),
        0x13 => "Pause".to_string(),
        0x14 => "Caps Lock".to_string(),
        0x1B => "Escape".to_string(),
        0x20 => "Space".to_string(),
        0x21 => "Page Up".to_string(),
        0x22 => "Page Down".to_string(),
        0x23 => "End".to_string(),
        0x24 => "Home".to_string(),
        0x25 => "Left Arrow".to_string(),
        0x26 => "Up Arrow".to_string(),
        0x27 => "Right Arrow".to_string(),
        0x28 => "Down Arrow".to_string(),
        0x2D => "Insert".to_string(),
        0x2E => "Delete".to_string(),
        0x30..=0x39 => format!("{}", code - 0x30),
        0x41..=0x5A => char::from(code as u8).to_string(),
        0x60..=0x69 => format!("Numpad {}", code - 0x60),
        0x6A => "Numpad *".to_string(),
        0x6B => "Numpad +".to_string(),
        0x6D => "Numpad -".to_string(),
        0x6E => "Numpad .".to_string(),
        0x6F => "Numpad /".to_string(),
        0x70..=0x87 => format!("F{}", code - 0x70 + 1),
        0x90 => "Num Lock".to_string(),
        0x91 => "Scroll Lock".to_string(),
        0xA0 => "Left Shift".to_string(),
        0xA1 => "Right Shift".to_string(),
        0xA2 => "Left Ctrl".to_string(),
        0xA3 => "Right Ctrl".to_string(),
        0xA4 => "Left Alt".to_string(),
        0xA5 => "Right Alt".to_string(),
        0xC0 => "` ~".to_string(),
        0xDB => "[ {".to_string(),
        0xDC => "\\ |".to_string(),
        0xDD => "] }".to_string(),
        0xDE => "' \"".to_string(),
        _ => format!("Key 0x{:02X}", code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_codes_are_what_the_hook_reports() {
        // The hook maps WM_LBUTTON*, WM_RBUTTON*, WM_MBUTTON* to 1, 2, 3 and XBUTTON1/2 to 4, 5.
        let codes: Vec<u32> = MOUSE_BUTTONS.iter().map(|b| b.code).collect();
        assert_eq!(codes, vec![1, 2, 3, 4, 5]);
        assert_eq!(key_name(3, true), "Middle Mouse");
        assert_eq!(key_name(4, true), "Mouse 4 (Back)");
        assert_eq!(key_name(5, true), "Mouse 5 (Forward)");
    }

    #[test]
    fn mouse_buttons_are_polled_by_their_virtual_keys() {
        // VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2
        let vks: Vec<u32> = MOUSE_BUTTONS.iter().map(|b| b.vk).collect();
        assert_eq!(vks, vec![0x01, 0x02, 0x04, 0x05, 0x06]);
    }

    #[test]
    fn capture_covers_letters_digits_space_and_arrows_but_not_generic_modifiers() {
        let vks: Vec<u32> = capturable_keyboard_vks().collect();
        for vk in [0x03, 0x41, 0x5A, 0x30, 0x39, 0x20, 0x25, 0x28, 0x13, 0x14, 0x7C, 0x87, 0xA0, 0xA5] {
            assert!(vks.contains(&vk), "missing {vk:#x}");
        }
        for vk in [0x01, 0x02, 0x04, 0x05, 0x06, 0x10, 0x11, 0x12] {
            assert!(!vks.contains(&vk), "should not scan {vk:#x}");
        }
    }

    #[test]
    fn keyboard_names() {
        assert_eq!(key_name(0x41, false), "A");
        assert_eq!(key_name(0x37, false), "7");
        assert_eq!(key_name(0x20, false), "Space");
        assert_eq!(key_name(0x7C, false), "F13");
        assert_eq!(key_name(0x13, false), "Pause");
        assert_eq!(key_name(0x03, false), "Ctrl+Break");
        assert_eq!(key_name(0xFF, false), "Key 0xFF");
    }
}
