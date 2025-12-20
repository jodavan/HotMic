//! Windows dark mode support
//!
//! Uses DwmSetWindowAttribute (DWMWA_USE_IMMERSIVE_DARK_MODE) for title bar
//! and uxtheme.dll ordinals for system detection.
//!
//! Note: Win32 controls have limited dark mode support. Title bar and scrollbars
//! work well, but many controls (edit boxes, combo boxes) stay light-colored.
//! This is a fundamental limitation of Win32.

use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::Win32::UI::WindowsAndMessaging::EnumChildWindows;

/// Function signature for SetPreferredAppMode (ordinal 135)
type FnSetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;

/// Function signature for AllowDarkModeForWindow (ordinal 133)
type FnAllowDarkModeForWindow = unsafe extern "system" fn(HWND, i32) -> i32;

/// Function signature for ShouldAppsUseDarkMode (ordinal 132)
type FnShouldAppsUseDarkMode = unsafe extern "system" fn() -> i32;

static mut SET_PREFERRED_APP_MODE: Option<FnSetPreferredAppMode> = None;
static mut ALLOW_DARK_MODE_FOR_WINDOW: Option<FnAllowDarkModeForWindow> = None;
static mut SHOULD_APPS_USE_DARK_MODE: Option<FnShouldAppsUseDarkMode> = None;
static INITIALIZED: AtomicBool = AtomicBool::new(false);

/// Initialize dark mode APIs (call once at startup)
pub fn init_dark_mode() {
    if INITIALIZED.swap(true, Ordering::SeqCst) {
        return;
    }

    unsafe {
        let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else {
            log::debug!("Failed to load uxtheme.dll");
            return;
        };

        if let Some(proc) = GetProcAddress(uxtheme, windows::core::PCSTR(135 as *const u8)) {
            SET_PREFERRED_APP_MODE = Some(std::mem::transmute(proc));
        }
        if let Some(proc) = GetProcAddress(uxtheme, windows::core::PCSTR(133 as *const u8)) {
            ALLOW_DARK_MODE_FOR_WINDOW = Some(std::mem::transmute(proc));
        }
        if let Some(proc) = GetProcAddress(uxtheme, windows::core::PCSTR(132 as *const u8)) {
            SHOULD_APPS_USE_DARK_MODE = Some(std::mem::transmute(proc));
        }

        // Set app to AllowDark mode
        if let Some(f) = SET_PREFERRED_APP_MODE {
            f(1);
        }

        log::info!(
            "Dark mode initialized, system dark mode: {}",
            is_dark_mode_enabled()
        );
    }
}

/// Check if Windows is currently in dark mode
pub fn is_dark_mode_enabled() -> bool {
    unsafe { SHOULD_APPS_USE_DARK_MODE.map_or(false, |f| f() != 0) }
}

/// Apply dark title bar using DWM (Windows 10 2004+ / Windows 11)
fn apply_dark_title_bar(hwnd: HWND, dark: bool) {
    unsafe {
        let value: i32 = if dark { 1 } else { 0 };
        // DWMWA_USE_IMMERSIVE_DARK_MODE = 20
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &value as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Callback for EnumChildWindows
unsafe extern "system" fn apply_theme_callback(hwnd: HWND, _: LPARAM) -> BOOL {
    // Apply DarkMode_Explorer theme - works for scrollbars, list views, tree views
    let _ = SetWindowTheme(hwnd, w!("DarkMode_Explorer"), None);
    TRUE
}

/// Apply dark mode to a window and its children
///
/// This enables:
/// - Dark title bar (via DWM)
/// - Dark scrollbars
/// - Dark list/tree views
///
/// Note: Edit boxes, combo boxes, and some other controls stay light.
/// This is a Win32 limitation - use a modern UI framework for full dark mode.
pub fn apply_dark_mode_to_window_tree(hwnd: HWND) {
    if !is_dark_mode_enabled() {
        log::debug!("System is in light mode, skipping dark mode");
        return;
    }

    log::debug!("Applying dark mode to window");

    unsafe {
        // 1. Dark title bar (most visible improvement)
        apply_dark_title_bar(hwnd, true);

        // 2. Allow dark mode for the window (uxtheme)
        if let Some(f) = ALLOW_DARK_MODE_FOR_WINDOW {
            f(hwnd, 1);
        }

        // 3. Apply theme to main window
        let _ = SetWindowTheme(hwnd, w!("DarkMode_Explorer"), None);

        // 4. Apply theme to all child controls
        let _ = EnumChildWindows(hwnd, Some(apply_theme_callback), LPARAM(0));

        // 5. Force repaint
        let _ = InvalidateRect(hwnd, None, true);
    }
}
