mod schema;

pub use schema::*;

use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

/// Serializes saves: Settings and the tray can save from different threads, and both
/// write through the same temporary file.
static SAVE_LOCK: Mutex<()> = Mutex::new(());

/// Get the configuration directory path
pub fn config_dir() -> Result<PathBuf> {
    let base = dirs::config_dir().context("Failed to get config directory")?;
    Ok(base.join("HotMic"))
}

/// Get the configuration file path
pub fn config_file_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.json"))
}

/// A loaded configuration, and where an unreadable file was moved if it had to be replaced.
pub struct LoadedConfig {
    pub config: AppConfig,
    pub replaced_file: Option<PathBuf>,
}

/// Load configuration from disk, or create default if not exists
pub fn load_config() -> Result<LoadedConfig> {
    load_config_from(&config_file_path()?)
}

fn load_config_from(path: &Path) -> Result<LoadedConfig> {
    if !path.exists() {
        let config = AppConfig::default();
        save_config_to(path, &config)?;
        return Ok(LoadedConfig { config, replaced_file: None });
    }

    let content = fs::read(path).with_context(|| format!("Failed to read config from {:?}", path))?;

    match serde_json::from_slice(&content) {
        Ok(config) => Ok(LoadedConfig { config, replaced_file: None }),
        Err(e) => {
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let aside = path.with_extension(format!("json.invalid-{stamp}"));
            log::error!("Config {:?} is not valid ({}); moving it to {:?} and using defaults", path, e, aside);
            fs::rename(path, &aside)
                .with_context(|| format!("Failed to move invalid config {:?} to {:?}", path, aside))?;
            let config = AppConfig::default();
            save_config_to(path, &config)?;
            Ok(LoadedConfig { config, replaced_file: Some(aside) })
        }
    }
}

/// Save configuration to disk
pub fn save_config(config: &AppConfig) -> Result<()> {
    save_config_to(&config_file_path()?, config)
}

/// Save on a background thread, in the order calls are made. For callers on the thread that
/// owns the low-level hooks, which must not wait on the disk.
pub fn save_config_in_background(config: AppConfig) {
    let mut saver = SAVER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let (tx, _) = saver.get_or_insert_with(|| {
        let (tx, rx) = mpsc::channel::<AppConfig>();
        let worker = std::thread::spawn(move || {
            for config in rx {
                if let Err(e) = save_config(&config) {
                    log::error!("Failed to save config: {:#}", e);
                }
            }
        });
        (tx, worker)
    });
    if tx.send(config).is_err() {
        log::error!("Failed to save config: the save thread has stopped");
    }
}

/// Wait for every queued background save to finish. Call before the process exits,
/// which would otherwise end the save thread mid-queue.
pub fn finish_background_saves() {
    let saver = SAVER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    if let Some((tx, worker)) = saver {
        drop(tx);
        if worker.join().is_err() {
            log::error!("The config save thread panicked");
        }
    }
}

static SAVER: Mutex<Option<(mpsc::Sender<AppConfig>, JoinHandle<()>)>> = Mutex::new(None);

fn save_config_to(path: &Path, config: &AppConfig) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("Failed to create config dir {:?}", dir))?;
    }

    let content = serde_json::to_string_pretty(config)?;
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, content).with_context(|| format!("Failed to write config to {:?}", tmp))?;
    fs::rename(&tmp, path).with_context(|| format!("Failed to replace config {:?}", path))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hotmic-test-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("config.json")
    }

    #[test]
    fn partial_file_fills_missing_fields_with_defaults() {
        let path = temp_config_path("partial");
        fs::write(&path, r#"{ "hotkey": { "virtual_key": 19 }, "detection": { "silence_threshold_db": -40.0 } }"#).unwrap();

        let loaded = load_config_from(&path).unwrap();

        assert!(loaded.replaced_file.is_none());
        assert_eq!(loaded.config.hotkey.virtual_key, 19);
        assert_eq!(loaded.config.detection.silence_threshold_db, -40.0);
        assert_eq!(loaded.config.detection.grace_period_ms, DetectionConfig::default().grace_period_ms);
        assert!(loaded.config.monitoring_enabled);
        assert!(loaded.config.popup.enabled);
    }

    #[test]
    fn unparseable_file_is_moved_aside_and_defaults_are_saved() {
        let path = temp_config_path("broken");
        fs::write(&path, "{ not json").unwrap();

        let loaded = load_config_from(&path).unwrap();

        let aside = loaded.replaced_file.expect("broken file moved aside");
        assert_eq!(fs::read_to_string(&aside).unwrap(), "{ not json");
        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.hotkey, HotkeyConfig::default());
        assert_eq!(loaded.config.hotkey, HotkeyConfig::default());
    }

    #[test]
    fn non_utf8_file_is_moved_aside_and_defaults_are_saved() {
        let path = temp_config_path("binary");
        fs::write(&path, [0xFFu8, 0xFE, 0x00, 0x7B]).unwrap();

        let loaded = load_config_from(&path).unwrap();

        let aside = loaded.replaced_file.expect("binary file moved aside");
        assert_eq!(fs::read(&aside).unwrap(), vec![0xFFu8, 0xFE, 0x00, 0x7B]);
        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.hotkey, HotkeyConfig::default());
        assert_eq!(loaded.config.hotkey, HotkeyConfig::default());
    }

    #[test]
    fn concurrent_saves_all_succeed_and_leave_a_valid_file() {
        let path = temp_config_path("concurrent");
        let threads: Vec<_> = (0..8u32)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let mut config = AppConfig::default();
                    config.hotkey.virtual_key = 0x70 + i;
                    for _ in 0..25 {
                        save_config_to(&path, &config).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }

        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!((0x70..0x78).contains(&saved.hotkey.virtual_key));
    }

    #[test]
    fn save_replaces_existing_file_and_leaves_no_temp_file() {
        let path = temp_config_path("save");
        fs::write(&path, "old").unwrap();

        let mut config = AppConfig::default();
        config.hotkey.virtual_key = 0x91;
        save_config_to(&path, &config).unwrap();

        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.hotkey.virtual_key, 0x91);
        assert!(!path.with_extension("json.tmp").exists());
    }
}
