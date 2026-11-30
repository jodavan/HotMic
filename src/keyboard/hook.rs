use super::keys::MOUSE_BUTTONS;
use crate::main_thread::{self, WM_APP_PTT_CHANGED, WM_APP_SYNC_HOOKS};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK,
    KBDLLHOOKSTRUCT, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WINDOWS_HOOK_ID,
    WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

// Global state for hooks (required because hook callbacks are extern "system")
static KEYBOARD_HOOK: AtomicU64 = AtomicU64::new(0);
static MOUSE_HOOK: AtomicU64 = AtomicU64::new(0);
static PTT_KEY: AtomicU32 = AtomicU32::new(0x14); // Default: Caps Lock
static PTT_IS_MOUSE: AtomicBool = AtomicBool::new(false);
static PTT_PRESSED: AtomicBool = AtomicBool::new(false);

/// Check if PTT key is currently pressed
pub fn is_ptt_pressed() -> bool {
    PTT_PRESSED.load(Ordering::SeqCst)
}

/// Set the PTT key to monitor. A key that was held under the old setting counts as released.
pub fn set_ptt_key(virtual_key: u32, is_mouse: bool) {
    let old_key = PTT_KEY.swap(virtual_key, Ordering::SeqCst);
    let was_mouse = PTT_IS_MOUSE.swap(is_mouse, Ordering::SeqCst);
    if old_key != virtual_key || was_mouse != is_mouse {
        set_ptt_pressed(false);
    }
    if was_mouse != is_mouse {
        main_thread::post(WM_APP_SYNC_HOOKS);
    }
}

/// Hook callbacks run inside GetMessageW without making it return, so a change is posted
/// to wake the message loop.
fn set_ptt_pressed(pressed: bool) {
    if PTT_PRESSED.swap(pressed, Ordering::SeqCst) != pressed {
        main_thread::post(WM_APP_PTT_CHANGED);
    }
}

/// Low-level keyboard hook procedure
unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && !PTT_IS_MOUSE.load(Ordering::SeqCst) {
        let kb_struct = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        if kb_struct.vkCode == PTT_KEY.load(Ordering::SeqCst) {
            match wparam.0 as u32 {
                WM_KEYDOWN | WM_SYSKEYDOWN => set_ptt_pressed(true),
                WM_KEYUP | WM_SYSKEYUP => set_ptt_pressed(false),
                _ => {}
            }
        }
    }

    CallNextHookEx(None, code, wparam, lparam)
}

/// Low-level mouse hook procedure
unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && PTT_IS_MOUSE.load(Ordering::SeqCst) {
        let mouse_struct = &*(lparam.0 as *const MSLLHOOKSTRUCT);

        // Map mouse buttons to our virtual key codes
        // 1 = Left, 2 = Right, 3 = Middle, 4 = XButton1, 5 = XButton2
        let xbutton = (mouse_struct.mouseData >> 16) & 0xFFFF;
        let event = match wparam.0 as u32 {
            WM_LBUTTONDOWN => Some((1u32, true)),
            WM_LBUTTONUP => Some((1, false)),
            WM_RBUTTONDOWN => Some((2, true)),
            WM_RBUTTONUP => Some((2, false)),
            WM_MBUTTONDOWN => Some((3, true)),
            WM_MBUTTONUP => Some((3, false)),
            WM_XBUTTONDOWN => Some((3 + xbutton, true)),
            WM_XBUTTONUP => Some((3 + xbutton, false)),
            _ => None,
        };

        if let Some((button, pressed)) = event {
            if button == PTT_KEY.load(Ordering::SeqCst) {
                set_ptt_pressed(pressed);
            }
        }
    }

    CallNextHookEx(None, code, wparam, lparam)
}

type HookProc = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT;

/// Install only the hook the current PTT key needs, or none when monitoring is off.
/// A low-level hook routes every system input event of its kind through this thread.
/// Must run on the main thread.
pub fn sync_hooks(monitoring_enabled: bool) -> anyhow::Result<()> {
    // Remove the unneeded hook first: removing one clears the pressed state, and installing
    // one samples whether the key is already held, which must be the last word.
    if PTT_IS_MOUSE.load(Ordering::SeqCst) {
        set_hook(&KEYBOARD_HOOK, false, WH_KEYBOARD_LL, keyboard_hook_proc, "keyboard")?;
        set_hook(&MOUSE_HOOK, monitoring_enabled, WH_MOUSE_LL, mouse_hook_proc, "mouse")?;
    } else {
        set_hook(&MOUSE_HOOK, false, WH_MOUSE_LL, mouse_hook_proc, "mouse")?;
        set_hook(&KEYBOARD_HOOK, monitoring_enabled, WH_KEYBOARD_LL, keyboard_hook_proc, "keyboard")?;
    }
    Ok(())
}

/// Whether the configured PTT key is down right now. Used when a hook is installed, since a
/// key already held then sends no down event.
fn configured_key_is_down() -> bool {
    let code = PTT_KEY.load(Ordering::SeqCst);
    let vk = if PTT_IS_MOUSE.load(Ordering::SeqCst) {
        match MOUSE_BUTTONS.iter().find(|b| b.code == code) {
            Some(button) => button.vk,
            None => return false,
        }
    } else {
        code
    };
    let state = unsafe { GetAsyncKeyState(vk as i32) };
    state < 0
}

fn set_hook(slot: &AtomicU64, wanted: bool, kind: WINDOWS_HOOK_ID, proc: HookProc, name: &str) -> anyhow::Result<()> {
    let current = slot.load(Ordering::SeqCst);
    if wanted && current == 0 {
        let hook = unsafe { SetWindowsHookExW(kind, Some(proc), None, 0)? };
        slot.store(hook.0 as u64, Ordering::SeqCst);
        set_ptt_pressed(configured_key_is_down());
        log::info!("Installed {} hook", name);
    } else if !wanted && current != 0 {
        slot.store(0, Ordering::SeqCst);
        if let Err(e) = unsafe { UnhookWindowsHookEx(HHOOK(current as *mut std::ffi::c_void)) } {
            log::error!("Failed to remove {} hook: {}", name, e);
        }
        PTT_PRESSED.store(false, Ordering::SeqCst);
        log::info!("Removed {} hook", name);
    }
    Ok(())
}

/// Uninstall global hooks
pub fn uninstall_hooks() {
    if let Err(e) = sync_hooks(false) {
        log::error!("Failed to remove hooks: {}", e);
    }
}
