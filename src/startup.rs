use anyhow::{Context, Result};
use std::path::Path;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE_NAME: PCWSTR = w!("HotMic");

/// The Run value for `exe`. Quoted, so a path with spaces is not split into a program and arguments.
fn run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Set or remove the app from Windows startup
pub fn set_start_with_windows(enable: bool) -> Result<()> {
    unsafe {
        if enable {
            let exe = std::env::current_exe()?;
            let value: Vec<u16> = run_value(&exe).encode_utf16().chain(std::iter::once(0)).collect();
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                VALUE_NAME,
                REG_SZ.0,
                Some(value.as_ptr() as *const _),
                (value.len() * 2) as u32,
            )
            .ok()
            .context("Failed to add HotMic to Windows startup")?;
            log::info!("Added HotMic to Windows startup");
        } else {
            let result = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME);
            if result != ERROR_FILE_NOT_FOUND {
                result.ok().context("Failed to remove HotMic from Windows startup")?;
            }
            log::info!("Removed HotMic from Windows startup");
        }
    }
    Ok(())
}

/// Whether Windows starts this copy of HotMic at sign-in, read from the Run key.
pub fn starts_with_windows() -> Result<bool> {
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    result.ok().context("Failed to read the Windows startup entry")?;
    let len = (size as usize / 2).saturating_sub(1);
    let value = String::from_utf16_lossy(&buffer[..len]);
    match classify(&value, &std::env::current_exe()?) {
        RunEntry::ThisExe => Ok(true),
        RunEntry::ThisExeUnquoted => {
            // Windows still starts it; rewrite it in the quoted form. If that fails the old
            // value stays and still works, so report it and carry on.
            match set_start_with_windows(true) {
                Ok(()) => log::info!("Rewrote the Windows startup entry from v0.1.0 with quotes"),
                Err(e) => log::error!("Failed to rewrite the v0.1.0 startup entry: {:#}", e),
            }
            Ok(true)
        }
        RunEntry::Other => Ok(false),
    }
}

/// How a Run value relates to this exe.
#[derive(Debug, PartialEq)]
enum RunEntry {
    /// The quoted value written now
    ThisExe,
    /// The bare path v0.1.0 wrote
    ThisExeUnquoted,
    Other,
}

fn classify(value: &str, exe: &Path) -> RunEntry {
    if value == run_value(exe) {
        RunEntry::ThisExe
    } else if value == exe.display().to_string() {
        RunEntry::ThisExeUnquoted
    } else {
        RunEntry::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_value_quotes_paths_with_spaces() {
        assert_eq!(
            run_value(Path::new(r"C:\Program Files\HotMic\hotmic.exe")),
            r#""C:\Program Files\HotMic\hotmic.exe""#
        );
    }

    #[test]
    fn recognizes_the_quoted_and_the_v0_1_0_unquoted_value() {
        let exe = Path::new(r"C:\Tools\hotmic.exe");
        assert_eq!(classify(r#""C:\Tools\hotmic.exe""#, exe), RunEntry::ThisExe);
        // v0.1.0 wrote the bare path; it still starts this exe and is rewritten quoted
        assert_eq!(classify(r"C:\Tools\hotmic.exe", exe), RunEntry::ThisExeUnquoted);
        assert_eq!(classify(r#""C:\Other\hotmic.exe""#, exe), RunEntry::Other);
    }
}
