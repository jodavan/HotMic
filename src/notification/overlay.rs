//! Overlay notification window using raw Win32 API
//!
//! Creates a TOPMOST layered window that can appear over fullscreen games.

use std::sync::atomic::{AtomicBool, Ordering};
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
    GetSystemMetrics, KillTimer, PostQuitMessage, RegisterClassW, SetLayeredWindowAttributes,
    SetTimer, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, HMENU, HTTRANSPARENT,
    LWA_ALPHA, MA_NOACTIVATE, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNOACTIVATE, WM_DESTROY,
    WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

/// Overlay window dimensions
const OVERLAY_WIDTH: i32 = 320;
const OVERLAY_HEIGHT: i32 = 80;

/// Timer ID for auto-dismiss
const TIMER_ID: usize = 1;

/// Whether the window class has been registered
static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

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

        // Calculate position (bottom-right corner)
        let screen_width = GetSystemMetrics(SM_CXSCREEN);
        let screen_height = GetSystemMetrics(SM_CYSCREEN);
        let x = screen_width - OVERLAY_WIDTH - 20;
        let y = screen_height - OVERLAY_HEIGHT - 60; // Above taskbar

        // Create the overlay window with extended styles
        let ex_style = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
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
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            // Allow clicks to pass through
            LRESULT(HTTRANSPARENT as isize)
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
