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
