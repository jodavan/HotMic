//! Native Win32 popup notification window with auto-dismiss

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const MA_NOACTIVATE: i32 = 3;

const TIMER_ID: usize = 1;
const POPUP_WIDTH: i32 = 280;
const POPUP_HEIGHT: i32 = 80;

/// Show popup overlay notification that auto-dismisses
pub fn show_popup_notification(duration_ms: u64) {
    let duration = duration_ms as u32;

    std::thread::spawn(move || {
        unsafe {
            if let Err(e) = show_popup_inner(duration) {
                log::error!("Failed to show popup: {}", e);
            }
        }
    });
}

unsafe fn show_popup_inner(duration: u32) -> windows::core::Result<()> {
    // Register window class (ignore error if already registered)
    let class_name = w!("HotMicPopup");
    let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();

    let wc = WNDCLASSW {
        lpfnWndProc: Some(popup_wndproc),
        hInstance: hinstance,
        lpszClassName: class_name,
        hbrBackground: CreateSolidBrush(COLORREF(0x1a1a1a)),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);

    // Get screen size for bottom-right positioning
    let screen_w = GetSystemMetrics(SM_CXSCREEN);
    let screen_h = GetSystemMetrics(SM_CYSCREEN);
    let x = screen_w - POPUP_WIDTH - 20;
    let y = screen_h - POPUP_HEIGHT - 60; // Above taskbar

    // Create topmost popup window with layered flags to prevent focus stealing
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
        class_name,
        w!(""),
        WS_POPUP | WS_VISIBLE,
        x,
        y,
        POPUP_WIDTH,
        POPUP_HEIGHT,
        HWND::default(),
        None,
        hinstance,
        None,
    )?;

    // Make layered window fully opaque (required for WS_EX_LAYERED)
    SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;

    // Explicitly set position without activating
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        x,
        y,
        POPUP_WIDTH,
        POPUP_HEIGHT,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    )?;

    // Set timer for auto-close
    SetTimer(hwnd, TIMER_ID, duration, None);

    // Message loop for this window
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, hwnd, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    // Cleanup
    let _ = UnregisterClassW(class_name, hinstance);

    Ok(())
}

unsafe extern "system" fn popup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);

            // Fill background
            let mut rect = RECT::default();
            let _ = GetClientRect(hwnd, &mut rect);
            let bg_brush = CreateSolidBrush(COLORREF(0x1a1a1a));
            FillRect(hdc, &rect, bg_brush);
            let _ = DeleteObject(bg_brush);

            // Draw red border
            let border_pen = CreatePen(PS_SOLID, 2, COLORREF(0x4444ff)); // BGR format: red
            let old_pen = SelectObject(hdc, border_pen);
            let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
            Rectangle(hdc, 1, 1, POPUP_WIDTH - 1, POPUP_HEIGHT - 1);
            SelectObject(hdc, old_pen);
            SelectObject(hdc, old_brush);
            let _ = DeleteObject(border_pen);

            // Setup text
            SetBkMode(hdc, TRANSPARENT);

            // Draw warning icon
            SetTextColor(hdc, COLORREF(0x4444ff)); // Red in BGR
            let icon_text: Vec<u16> = "!".encode_utf16().chain(std::iter::once(0)).collect();
            TextOutW(hdc, 20, 25, &icon_text);

            // Draw main text
            let font = CreateFontW(
                18,
                0,
                0,
                0,
                FW_BOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                DEFAULT_QUALITY.0 as u32,
                DEFAULT_PITCH.0 as u32 | (FF_DONTCARE.0 as u32),
                w!("Segoe UI"),
            );
            let old_font = SelectObject(hdc, font);

            SetTextColor(hdc, COLORREF(0x4444ff)); // Red
            let title: Vec<u16> = "MIC MUTED!".encode_utf16().chain(std::iter::once(0)).collect();
            TextOutW(hdc, 50, 20, &title);

            // Draw subtitle with smaller font
            let small_font = CreateFontW(
                14,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                DEFAULT_QUALITY.0 as u32,
                DEFAULT_PITCH.0 as u32 | (FF_DONTCARE.0 as u32),
                w!("Segoe UI"),
            );
            SelectObject(hdc, small_font);

            SetTextColor(hdc, COLORREF(0x888888)); // Gray
            let subtitle: Vec<u16> = "Check your hardware mute".encode_utf16().chain(std::iter::once(0)).collect();
            TextOutW(hdc, 50, 45, &subtitle);

            SelectObject(hdc, old_font);
            let _ = DeleteObject(font);
            let _ = DeleteObject(small_font);

            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ID {
                let _ = KillTimer(hwnd, TIMER_ID);
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            // Make window click-through but still visible
            LRESULT(HTTRANSPARENT as isize)
        }
        WM_MOUSEACTIVATE => {
            // Prevent activation when clicked
            LRESULT(MA_NOACTIVATE as isize)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
