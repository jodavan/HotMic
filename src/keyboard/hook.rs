use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT,
    MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

// Global state for hooks (required because hook callbacks are extern "system")
// Store raw pointer values instead of HHOOK directly
static KEYBOARD_HOOK: AtomicU64 = AtomicU64::new(0);
static MOUSE_HOOK: AtomicU64 = AtomicU64::new(0);
static PTT_KEY: AtomicU32 = AtomicU32::new(0x14); // Default: Caps Lock
static PTT_IS_MOUSE: AtomicBool = AtomicBool::new(false);
static PTT_PRESSED: AtomicBool = AtomicBool::new(false);

use std::sync::atomic::AtomicU64;

/// Check if PTT key is currently pressed
pub fn is_ptt_pressed() -> bool {
    PTT_PRESSED.load(Ordering::SeqCst)
}

/// Set the PTT key to monitor
pub fn set_ptt_key(virtual_key: u32, is_mouse: bool) {
    PTT_KEY.store(virtual_key, Ordering::SeqCst);
    PTT_IS_MOUSE.store(is_mouse, Ordering::SeqCst);
}

/// Get the current PTT key
pub fn get_ptt_key() -> (u32, bool) {
    (
        PTT_KEY.load(Ordering::SeqCst),
        PTT_IS_MOUSE.load(Ordering::SeqCst),
    )
}

/// Low-level keyboard hook procedure
unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && !PTT_IS_MOUSE.load(Ordering::SeqCst) {
        let kb_struct = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let ptt_key = PTT_KEY.load(Ordering::SeqCst);

        if kb_struct.vkCode == ptt_key {
            let pressed = match wparam.0 as u32 {
                x if x == WM_KEYDOWN => true,
                x if x == WM_SYSKEYDOWN => true,
                x if x == WM_KEYUP => false,
                x if x == WM_SYSKEYUP => false,
                _ => PTT_PRESSED.load(Ordering::SeqCst),
            };
            PTT_PRESSED.store(pressed, Ordering::SeqCst);
        }
    }

    CallNextHookEx(None, code, wparam, lparam)
}

/// Low-level mouse hook procedure
unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && PTT_IS_MOUSE.load(Ordering::SeqCst) {
        let mouse_struct = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let ptt_key = PTT_KEY.load(Ordering::SeqCst);

        // Map mouse buttons to our virtual key codes
        // 1 = Left, 2 = Right, 3 = Middle, 4 = XButton1, 5 = XButton2
        let (button, pressed) = match wparam.0 as u32 {
            x if x == WM_LBUTTONDOWN => (1u32, true),
            x if x == WM_LBUTTONUP => (1, false),
            x if x == WM_RBUTTONDOWN => (2, true),
            x if x == WM_RBUTTONUP => (2, false),
            x if x == WM_MBUTTONDOWN => (3, true),
            x if x == WM_MBUTTONUP => (3, false),
            x if x == WM_XBUTTONDOWN => {
                let xbutton = ((mouse_struct.mouseData >> 16) & 0xFFFF) as u32;
                (3 + xbutton, true) // XButton1 = 4, XButton2 = 5
            }
            x if x == WM_XBUTTONUP => {
                let xbutton = ((mouse_struct.mouseData >> 16) & 0xFFFF) as u32;
                (3 + xbutton, false)
            }
            _ => (0, false),
        };

        if button == ptt_key {
            PTT_PRESSED.store(pressed, Ordering::SeqCst);
        }
    }

    CallNextHookEx(None, code, wparam, lparam)
}

/// Install global keyboard and mouse hooks
pub fn install_hooks() -> anyhow::Result<()> {
    unsafe {
        // Install keyboard hook
        let kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0)?;
        KEYBOARD_HOOK.store(kb_hook.0 as u64, Ordering::SeqCst);

        // Install mouse hook
        let mouse_hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0)?;
        MOUSE_HOOK.store(mouse_hook.0 as u64, Ordering::SeqCst);
    }

    log::info!("Keyboard and mouse hooks installed");
    Ok(())
}

/// Uninstall global hooks
pub fn uninstall_hooks() {
    unsafe {
        let kb_ptr = KEYBOARD_HOOK.load(Ordering::SeqCst);
        if kb_ptr != 0 {
            let hook = HHOOK(kb_ptr as *mut std::ffi::c_void);
            let _ = UnhookWindowsHookEx(hook);
        }

        let mouse_ptr = MOUSE_HOOK.load(Ordering::SeqCst);
        if mouse_ptr != 0 {
            let hook = HHOOK(mouse_ptr as *mut std::ffi::c_void);
            let _ = UnhookWindowsHookEx(hook);
        }
    }
    log::info!("Hooks uninstalled");
}

/// Get human-readable name for a virtual key code
pub fn key_name(vk: u32, is_mouse: bool) -> String {
    if is_mouse {
        return match vk {
            1 => "Left Mouse".to_string(),
            2 => "Right Mouse".to_string(),
            3 => "Middle Mouse".to_string(),
            4 => "Mouse 4 (Back)".to_string(),
            5 => "Mouse 5 (Forward)".to_string(),
            _ => format!("Mouse {}", vk),
        };
    }

    match vk {
        0x08 => "Backspace".to_string(),
        0x09 => "Tab".to_string(),
        0x0D => "Enter".to_string(),
        0x10 => "Shift".to_string(),
        0x11 => "Ctrl".to_string(),
        0x12 => "Alt".to_string(),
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
        0x30..=0x39 => format!("{}", vk - 0x30),
        0x41..=0x5A => {
            let c = (vk - 0x41 + 65) as u8 as char; // 65 = 'A'
            format!("{}", c)
        }
        0x60..=0x69 => format!("Numpad {}", vk - 0x60),
        0x6A => "Numpad *".to_string(),
        0x6B => "Numpad +".to_string(),
        0x6D => "Numpad -".to_string(),
        0x6E => "Numpad .".to_string(),
        0x6F => "Numpad /".to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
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
        _ => format!("Key 0x{:02X}", vk),
    }
}
