//! Wake-up messages for the thread that runs the message loop.
//!
//! Hook callbacks and other threads cannot touch the app state directly, so they post one of
//! these thread messages and the loop does the work.

use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};

/// The PTT key went down or up.
pub const WM_APP_PTT_CHANGED: u32 = WM_APP + 1;
/// The PTT key changed between keyboard and mouse.
pub const WM_APP_SYNC_HOOKS: u32 = WM_APP + 2;
/// The settings window saved a new configuration.
pub const WM_APP_CONFIG_SAVED: u32 = WM_APP + 3;

static MAIN_THREAD_ID: AtomicU32 = AtomicU32::new(0);

/// Record the calling thread as the one that runs the message loop.
pub fn register_current() {
    MAIN_THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
}

/// Post `msg` to the message loop. Does nothing before the loop thread registered.
pub fn post(msg: u32) {
    let thread = MAIN_THREAD_ID.load(Ordering::SeqCst);
    if thread == 0 {
        return;
    }
    if let Err(e) = unsafe { PostThreadMessageW(thread, msg, WPARAM(0), LPARAM(0)) } {
        log::error!("Failed to post message {:#x} to the main thread: {}", msg, e);
    }
}
