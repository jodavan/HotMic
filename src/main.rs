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
        let mutex = CreateMutexW(None, true, w!("Local\\HotMic_SingleInstance"))?;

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
    let (log, writer) = LogWriter::spawn(file);
    *LOG_WRITER.lock().unwrap_or_else(|p| p.into_inner()) = Some(writer);

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format_timestamp(Some(env_logger::fmt::TimestampPrecision::Millis))
        .target(env_logger::Target::Pipe(Box::new(log)))
        .init();
    Ok(path)
}

static LOG_WRITER: std::sync::Mutex<Option<LogWriter>> = std::sync::Mutex::new(None);

/// Write every queued log line before the process exits.
fn finish_logging() {
    if let Some(writer) = LOG_WRITER.lock().unwrap_or_else(|p| p.into_inner()).take() {
        writer.finish();
    }
}

/// The logger's output: it queues each line for the writer thread, so logging never makes the
/// thread that owns the input hooks wait on the disk.
struct QueuedLog(std::sync::mpsc::Sender<Option<Vec<u8>>>);

impl std::io::Write for QueuedLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = self.0.send(Some(buf.to_vec()));
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The thread that writes queued log lines to the file.
struct LogWriter {
    queue: std::sync::mpsc::Sender<Option<Vec<u8>>>,
    thread: std::thread::JoinHandle<()>,
}

impl LogWriter {
    fn spawn(mut file: impl std::io::Write + Send + 'static) -> (QueuedLog, LogWriter) {
        let (queue, lines) = std::sync::mpsc::channel::<Option<Vec<u8>>>();
        let thread = std::thread::spawn(move || {
            // None is the end marker sent by finish; a write error drops that line only.
            while let Ok(Some(line)) = lines.recv() {
                let _ = file.write_all(&line);
            }
            let _ = file.flush();
        });
        (QueuedLog(queue.clone()), LogWriter { queue, thread })
    }

    fn finish(self) {
        let _ = self.queue.send(None);
        let _ = self.thread.join();
    }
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

    let result = run();
    if let Err(e) = &result {
        log::error!("HotMic stopped with an error: {:#}", e);
    }
    finish_logging();
    if let Err(e) = result {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    /// A file stand-in that the test can read back.
    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl Write for Shared {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn queued_log_lines_are_written_by_the_time_the_writer_finishes() {
        let file = Shared::default();
        let (mut log, writer) = LogWriter::spawn(file.clone());
        log.write_all(b"one\n").unwrap();
        log.write_all(b"two\n").unwrap();
        writer.finish();
        assert_eq!(&*file.0.lock().unwrap(), b"one\ntwo\n");
    }

    /// A file whose first write waits until the test opens the gate (or 3 s pass), like a
    /// stalled disk.
    struct Stalled {
        gate: Option<std::sync::mpsc::Receiver<()>>,
        file: Shared,
    }
    impl Write for Stalled {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if let Some(gate) = self.gate.take() {
                let _ = gate.recv_timeout(std::time::Duration::from_secs(3));
            }
            self.file.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn logging_does_not_wait_for_a_stalled_file_and_exit_writes_everything() {
        let file = Shared::default();
        let (open_gate, gate) = std::sync::mpsc::channel();
        let (mut log, writer) = LogWriter::spawn(Stalled { gate: Some(gate), file: file.clone() });

        let started = std::time::Instant::now();
        log.write_all(b"one\n").unwrap();
        log.write_all(b"two\n").unwrap();
        // The file write is still stalled, but logging has already returned.
        assert!(started.elapsed() < std::time::Duration::from_millis(500));
        assert!(file.0.lock().unwrap().is_empty());

        open_gate.send(()).unwrap();
        writer.finish();
        assert_eq!(&*file.0.lock().unwrap(), b"one\ntwo\n");
    }
}
