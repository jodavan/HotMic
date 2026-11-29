#![windows_subsystem = "windows"]

mod app;
mod audio;
mod config;
mod detection;
mod keyboard;
mod main_thread;
mod notification;
mod startup;
mod tray;
mod ui;

use anyhow::Result;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

/// Ensure only one instance of the application runs
fn ensure_single_instance() -> Result<Option<HANDLE>> {
    unsafe {
        let mutex = CreateMutexW(None, true, w!("Global\\HotMic_SingleInstance"))?;

        // Check if another instance is already running
        if GetLastError().0 == 183 {
            // ERROR_ALREADY_EXISTS
            return Ok(None);
        }

        Ok(Some(mutex))
    }
}

/// Send log output to %APPDATA%\HotMic\hotmic.log, keeping the previous run's log as hotmic.log.old.
/// The release build has no console, so stderr would be lost.
fn init_logging() -> Result<std::path::PathBuf> {
    let dir = config::config_dir()?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("hotmic.log");
    if path.exists() {
        let _ = std::fs::rename(&path, dir.join("hotmic.log.old"));
    }
    let file = std::fs::File::create(&path)?;

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format_timestamp(Some(env_logger::fmt::TimestampPrecision::Millis))
        .target(env_logger::Target::Pipe(Box::new(file)))
        .init();
    Ok(path)
}

fn show_fatal_error(message: &str) {
    let text: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), w!("HotMic"), MB_OK | MB_ICONERROR);
    }
}

fn main() -> Result<()> {
    // Before touching the log: a second launch must not rotate the running instance's log.
    let _mutex = match ensure_single_instance() {
        Ok(Some(m)) => m,
        Ok(None) => return Ok(()),
        Err(e) => {
            show_fatal_error(&format!("HotMic could not check for another running copy: {e:#}"));
            return Err(e);
        }
    };

    let log_path = match init_logging() {
        Ok(path) => Some(path),
        Err(e) => {
            show_fatal_error(&format!("HotMic could not create its log file: {e:#}"));
            None
        }
    };

    log::info!("HotMic starting...");

    if let Err(e) = run() {
        log::error!("HotMic stopped with an error: {:#}", e);
        let where_logged = log_path.map(|p| format!("\n\nDetails are in {}.", p.display())).unwrap_or_default();
        show_fatal_error(&format!("HotMic stopped with an error: {e:#}{where_logged}"));
        return Err(e);
    }
    Ok(())
}

fn run() -> Result<()> {
    // Create and run the application
    let mut app = app::App::new()?;
    app.run()?;

    Ok(())
}
