//! Overlay notification window using raw Win32 API
//!
//! Creates a TOPMOST layered window that can appear over fullscreen games.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    FrameRect, SelectObject, SetBkMode, SetTextColor, HFONT, PAINTSTRUCT, TRANSPARENT,
    DT_CENTER, DT_SINGLELINE, DT_VCENTER, FW_BOLD,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    KillTimer, PostMessageW, PostQuitMessage, RegisterClassW, SetLayeredWindowAttributes,
    SetTimer, ShowWindow, SystemParametersInfoW, TranslateMessage, CS_HREDRAW, CS_VREDRAW, HMENU,
    LWA_ALPHA, MA_NOACTIVATE, MSG, SPI_GETWORKAREA, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_CLOSE, WM_DESTROY,
    WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};

/// Overlay window dimensions
const OVERLAY_WIDTH: i32 = 320;
const OVERLAY_HEIGHT: i32 = 80;

/// Timer ID for auto-dismiss
const TIMER_ID: usize = 1;

/// Whether the window class has been registered
static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

/// The overlay currently on screen, so a new alert replaces it instead of stacking on it.
static CURRENT_OVERLAY: AtomicIsize = AtomicIsize::new(0);

/// Show overlay notification at bottom-right corner of screen
/// Spawns a new thread to avoid blocking the main UI
pub fn show_overlay_notification(duration_ms: u64) {
    std::thread::spawn(move || {
        if let Err(e) = show_overlay_inner(duration_ms) {
            log::error!("Failed to show overlay notification: {}", e);
        }
    });
}

/// Internal implementation - runs on spawned thread
fn show_overlay_inner(duration_ms: u64) -> anyhow::Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = w!("HotMicOverlay");

        // Register window class once
        if !CLASS_REGISTERED.swap(true, Ordering::SeqCst) {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(overlay_wndproc),
                hInstance: instance.into(),
                lpszClassName: class_name,
                hbrBackground: CreateSolidBrush(COLORREF(0x1a1a1a)), // Dark background
                ..Default::default()
            };

            if RegisterClassW(&wc) == 0 {
                CLASS_REGISTERED.store(false, Ordering::SeqCst);
                anyhow::bail!("Failed to register overlay window class");
            }
        }

        // Bottom-right corner of the primary monitor's work area, which excludes the taskbar
        let mut work_area = RECT::default();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work_area as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
        let x = work_area.right - OVERLAY_WIDTH - 20;
        let y = work_area.bottom - OVERLAY_HEIGHT - 20;

        // Create the overlay window with extended styles
        // A layered window with WS_EX_TRANSPARENT passes mouse input to the windows below it,
        // including other programs, so the alert never blocks the tray or a game.
        let ex_style = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;
        let style = WS_POPUP | WS_VISIBLE;

        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("HotMic Alert"),
            style,
            x,
            y,
            OVERLAY_WIDTH,
            OVERLAY_HEIGHT,
            HWND::default(),
            HMENU::default(),
            instance,
            None,
        )?;

        let previous = CURRENT_OVERLAY.swap(hwnd.0 as isize, Ordering::SeqCst);
        if previous != 0 {
            // The previous overlay lives on its own thread; WM_CLOSE makes it destroy itself there.
            let _ = PostMessageW(HWND(previous as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
        }

        // Set window transparency (semi-transparent)
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 230, LWA_ALPHA)?;

        // Show window without activating
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        // Set timer for auto-dismiss
        SetTimer(hwnd, TIMER_ID, duration_ms as u32, None);

        // Message loop for this overlay window
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }

        Ok(())
    }
}

/// Window procedure for overlay window
unsafe extern "system" fn overlay_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint_overlay(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            // Auto-dismiss timer fired
            let _ = KillTimer(hwnd, TIMER_ID);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = CURRENT_OVERLAY.compare_exchange(hwnd.0 as isize, 0, Ordering::SeqCst, Ordering::SeqCst);
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => {
            // Prevent activation when clicked
            LRESULT(MA_NOACTIVATE as isize)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Paint the overlay content
unsafe fn paint_overlay(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);

    if hdc.is_invalid() {
        return;
    }

    // Get client rect
    let mut rect = RECT::default();
    let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect);

    // Fill background (dark)
    let bg_brush = CreateSolidBrush(COLORREF(0x1a1a1a));
    FillRect(hdc, &rect, bg_brush);
    let _ = DeleteObject(bg_brush);

    // Draw border (orange/warning color)
    let border_brush = CreateSolidBrush(COLORREF(0x0066ff)); // Orange in BGR
    FrameRect(hdc, &rect, border_brush);
    let _ = DeleteObject(border_brush);

    // Create font
    let font: HFONT = CreateFontW(
        24,                          // Height
        0,                           // Width (auto)
        0,                           // Escapement
        0,                           // Orientation
        FW_BOLD.0 as i32,            // Weight
        0,                           // Italic
        0,                           // Underline
        0,                           // Strikeout
        0,                           // Charset
        0,                           // Output precision
        0,                           // Clip precision
        0,                           // Quality
        0,                           // Pitch and family
        w!("Segoe UI"),              // Font name
    );

    let old_font = SelectObject(hdc, font);
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, COLORREF(0x00ffffff)); // White text

    // Draw warning text
    let mut text: Vec<u16> = "⚠ MIC MUTED!".encode_utf16().collect();
    let mut text_rect = RECT {
        left: rect.left + 10,
        top: rect.top,
        right: rect.right - 10,
        bottom: rect.bottom - 20,
    };
    DrawTextW(
        hdc,
        &mut text,
        &mut text_rect,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    // Draw subtitle
    let subtitle_font: HFONT = CreateFontW(
        14,
        0,
        0,
        0,
        400, // Normal weight
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        w!("Segoe UI"),
    );
    SelectObject(hdc, subtitle_font);
    SetTextColor(hdc, COLORREF(0x00aaaaaa)); // Light gray

    let mut subtitle: Vec<u16> = "PTT pressed but no audio detected".encode_utf16().collect();
    let mut subtitle_rect = RECT {
        left: rect.left + 10,
        top: rect.top + 40,
        right: rect.right - 10,
        bottom: rect.bottom - 5,
    };
    DrawTextW(
        hdc,
        &mut subtitle,
        &mut subtitle_rect,
        DT_CENTER | DT_SINGLELINE,
    );

    // Cleanup
    SelectObject(hdc, old_font);
    let _ = DeleteObject(font);
    let _ = DeleteObject(subtitle_font);

    let _ = EndPaint(hwnd, &ps);
}
