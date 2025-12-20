mod schema;

pub use schema::*;

use anyhow::{Context, Result};
use std::fs;
use std::path::PathBuf;

/// Get the configuration directory path
pub fn config_dir() -> Result<PathBuf> {
    let base = dirs::config_dir().context("Failed to get config directory")?;
    Ok(base.join("HotMic"))
}

/// Get the configuration file path
pub fn config_file_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.json"))
}

/// Load configuration from disk, or create default if not exists
pub fn load_config() -> Result<AppConfig> {
    let path = config_file_path()?;

    if !path.exists() {
        let config = AppConfig::default();
        save_config(&config)?;
        return Ok(config);
    }

    let content = fs::read_to_string(&path)
        .with_context(|| format!("Failed to read config from {:?}", path))?;

    let config: AppConfig =
        serde_json::from_str(&content).with_context(|| "Failed to parse config JSON")?;

    Ok(config)
}

/// Save configuration to disk
pub fn save_config(config: &AppConfig) -> Result<()> {
    let dir = config_dir()?;
    fs::create_dir_all(&dir).with_context(|| format!("Failed to create config dir {:?}", dir))?;

    let path = config_file_path()?;
    let content = serde_json::to_string_pretty(config)?;

    fs::write(&path, content).with_context(|| format!("Failed to write config to {:?}", path))?;

    Ok(())
}
