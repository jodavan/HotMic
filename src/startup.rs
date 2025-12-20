use anyhow::Result;
use windows::core::w;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_SZ,
};

/// Set or remove the app from Windows startup
pub fn set_start_with_windows(enable: bool) -> Result<()> {
    let exe_path = std::env::current_exe()?;
    let exe_str = exe_path.to_string_lossy();

    unsafe {
        let mut key: HKEY = HKEY::default();
        let subkey = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

        let result = RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_SET_VALUE, &mut key);

        if result.is_err() {
            return Err(anyhow::anyhow!("Failed to open registry key"));
        }

        let value_name = w!("HotMic");

        if enable {
            // Add to startup
            let value_wide: Vec<u16> = exe_str.encode_utf16().chain(std::iter::once(0)).collect();
            let value_bytes =
                std::slice::from_raw_parts(value_wide.as_ptr() as *const u8, value_wide.len() * 2);

            let result = RegSetValueExW(
                key,
                value_name,
                0,
                REG_SZ,
                Some(value_bytes),
            );

            let _ = RegCloseKey(key);

            if result.is_err() {
                return Err(anyhow::anyhow!("Failed to set registry value"));
            }

            log::info!("Added HotMic to Windows startup");
        } else {
            // Remove from startup
            let _ = RegDeleteValueW(key, value_name);
            let _ = RegCloseKey(key);
            log::info!("Removed HotMic from Windows startup");
        }

        Ok(())
    }
}
