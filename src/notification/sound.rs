//! Sound notification module using Windows PlaySoundW and MessageBeep APIs

use anyhow::Result;
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{
    PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT,
};

/// Windows Media folder path
const WINDOWS_MEDIA_PATH: &str = r"C:\Windows\Media";

/// List all WAV files in the Windows Media folder
/// Returns Vec of (display_name, full_path)
pub fn list_system_sounds() -> Vec<(String, String)> {
    let mut sounds = Vec::new();

    if let Ok(entries) = std::fs::read_dir(WINDOWS_MEDIA_PATH) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "wav").unwrap_or(false) {
                if let Some(name) = path.file_stem() {
                    let display_name = name.to_string_lossy().to_string();
                    let full_path = path.to_string_lossy().to_string();
                    sounds.push((display_name, full_path));
                }
            }
        }
    }

    // Sort alphabetically by display name
    sounds.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    sounds
}

/// Play a sound from a file path
pub fn play_sound_file(path: &str) -> Result<()> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        let result = PlaySoundW(PCWSTR(wide.as_ptr()), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
        if result.as_bool() {
            log::debug!("Played sound: {}", path);
            return Ok(());
        }
    }

    anyhow::bail!("Failed to play sound: {}", path)
}

/// Play a custom WAV file
pub fn play_custom_sound(path: &Path) -> Result<()> {
    if !path.exists() {
        anyhow::bail!("Sound file does not exist: {:?}", path);
    }

    let wide: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let result = PlaySoundW(
            PCWSTR(wide.as_ptr()),
            None,
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        );
        if !result.as_bool() {
            anyhow::bail!("Failed to play custom sound: {:?}", path);
        }
    }

    log::debug!("Played custom sound: {:?}", path);
    Ok(())
}

/// Play notification sound based on config
pub fn play_notification_sound(config: &crate::config::SoundConfig) -> Result<()> {
    if !config.enabled {
        return Ok(());
    }

    if config.use_custom_file {
        if let Some(ref path_str) = config.custom_file_path {
            play_custom_sound(Path::new(path_str))?;
        }
    } else if let Some(ref path) = config.system_sound_path {
        play_sound_file(path)?;
    }

    Ok(())
}
