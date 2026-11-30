use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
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
    set_entry(RUN_KEY, enable, &std::env::current_exe)
}

/// `exe` is looked up only when adding, so removing never depends on it.
fn set_entry(key: PCWSTR, enable: bool, exe: &dyn Fn() -> std::io::Result<PathBuf>) -> Result<()> {
    if enable {
        write_entry(key, &run_value(&exe()?)).context("Failed to add HotMic to Windows startup")?;
        log::info!("Added HotMic to Windows startup");
    } else {
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, VALUE_NAME) };
        if result != ERROR_FILE_NOT_FOUND {
            result.ok().context("Failed to remove HotMic from Windows startup")?;
        }
        log::info!("Removed HotMic from Windows startup");
    }
    Ok(())
}

fn write_entry(key: PCWSTR, value: &str) -> windows::core::Result<()> {
    let value: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            VALUE_NAME,
            REG_SZ.0,
            Some(value.as_ptr() as *const _),
            (value.len() * 2) as u32,
        )
        .ok()
    }
}

/// The HotMic value under `key`, or None when there is none.
fn read_entry(key: PCWSTR) -> Result<Option<String>> {
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    result.ok().context("Failed to read the Windows startup entry")?;
    let len = (size as usize / 2).saturating_sub(1);
    Ok(Some(String::from_utf16_lossy(&buffer[..len])))
}

/// Whether Windows starts this copy of HotMic at sign-in, read from the Run key.
pub fn starts_with_windows() -> Result<bool> {
    starts_exe(RUN_KEY, &std::env::current_exe)
}

/// Whether the value under `key` starts `exe`. A bare path written by v0.1.0 is rewritten quoted.
fn starts_exe(key: PCWSTR, exe: &dyn Fn() -> std::io::Result<PathBuf>) -> Result<bool> {
    let Some(value) = read_entry(key)? else { return Ok(false) };
    // Looked up only once there is an entry, so having none never depends on it.
    match classify(&value, &exe()?) {
        RunEntry::ThisExe => Ok(true),
        RunEntry::ThisExeUnquoted => {
            // Windows still starts it; rewrite it in the quoted form. If that fails the old
            // value stays and still works, so report it and carry on.
            match set_entry(key, true, exe) {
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

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A throwaway key under HKCU. Dropping it deletes it, also when the test panics.
    struct TestKey(Vec<u16>);

    impl TestKey {
        fn delete(&self) -> windows::Win32::Foundation::WIN32_ERROR {
            unsafe { windows::Win32::System::Registry::RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(self.0.as_ptr())) }
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = self.delete();
        }
    }

    #[test]
    fn a_v0_1_0_entry_is_rewritten_quoted_and_still_counts_as_on() {
        // A throwaway key under HKCU, never the real Run key
        let parent = format!("Software\\HotMic-test-{}-rewrite", std::process::id());
        let test_key = TestKey(wide(&parent));
        let key_w = wide(&format!("{parent}\\Run"));
        let key = PCWSTR(key_w.as_ptr());
        let exe = || Ok(PathBuf::from(r"C:\Tools\hotmic.exe"));

        write_entry(key, r"C:\Tools\hotmic.exe").unwrap();
        assert!(starts_exe(key, &exe).unwrap());
        assert_eq!(read_entry(key).unwrap().as_deref(), Some(r#""C:\Tools\hotmic.exe""#));
        assert_eq!(test_key.delete(), windows::Win32::Foundation::ERROR_SUCCESS);
    }

    #[test]
    fn removing_and_reading_no_entry_do_not_need_the_exe_path() {
        let parent = format!("Software\\HotMic-test-{}-noexe", std::process::id());
        let test_key = TestKey(wide(&parent));
        let key_w = wide(&format!("{parent}\\Run"));
        let key = PCWSTR(key_w.as_ptr());
        let no_exe = || Err(std::io::Error::other("exe path unavailable"));

        assert!(!starts_exe(key, &no_exe).unwrap());
        write_entry(key, r#""C:\Tools\hotmic.exe""#).unwrap();
        set_entry(key, false, &no_exe).unwrap();
        assert_eq!(read_entry(key).unwrap(), None);
        assert_eq!(test_key.delete(), windows::Win32::Foundation::ERROR_SUCCESS);
    }
}
