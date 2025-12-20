#![windows_subsystem = "windows"]

mod app;
mod audio;
mod config;
mod detection;
mod keyboard;
mod notification;
mod startup;
mod tray;
mod ui;

use anyhow::Result;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

/// Ensure only one instance of the application runs
fn ensure_single_instance() -> Result<Option<HANDLE>> {
    unsafe {
        let mutex = CreateMutexW(None, true, w!("Global\\HotMic_SingleInstance"))?;

        // Check if another instance is already running
        if GetLastError().0 == 183 {
            // ERROR_ALREADY_EXISTS
            log::warn!("Another instance of HotMic is already running");
            return Ok(None);
        }

        Ok(Some(mutex))
    }
}

fn main() -> Result<()> {
    // Initialize logging
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format_timestamp(Some(env_logger::fmt::TimestampPrecision::Millis))
        .init();

    log::info!("HotMic starting...");

    // Ensure single instance
    let _mutex = match ensure_single_instance()? {
        Some(m) => m,
        None => {
            log::error!("Another instance is already running. Exiting.");
            return Ok(());
        }
    };

    // Create and run the application
    let mut app = app::App::new()?;
    app.run()?;

    Ok(())
}
