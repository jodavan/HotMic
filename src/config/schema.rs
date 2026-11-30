use serde::{Deserialize, Serialize};

/// Virtual key code for PTT hotkey
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HotkeyConfig {
    /// Windows virtual key code (e.g., 0x14 for Caps Lock)
    pub virtual_key: u32,
    /// Human-readable name for display
    #[serde(default)]
    pub display_name: String,
    /// Whether this is a mouse button (uses mouse hook instead)
    #[serde(default)]
    pub is_mouse_button: bool,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            virtual_key: 0x14, // VK_CAPITAL (Caps Lock)
            display_name: String::from("Caps Lock"),
            is_mouse_button: false,
        }
    }
}

/// Detection timing configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DetectionConfig {
    /// Silence threshold in dB (default: -50.0)
    pub silence_threshold_db: f32,
    /// Grace period before checking audio (ms)
    pub grace_period_ms: u64,
    /// How long silence must persist before alerting (ms)
    pub sustained_silence_ms: u64,
    /// Cooldown between notifications (ms)
    pub notification_cooldown_ms: u64,
}

impl Default for DetectionConfig {
    fn default() -> Self {
        Self {
            silence_threshold_db: -50.0,
            grace_period_ms: 300,
            sustained_silence_ms: 500,
            notification_cooldown_ms: 5000,
        }
    }
}

/// Sound notification configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundConfig {
    /// Enable sound notifications
    pub enabled: bool,
    /// Use custom WAV file instead of system sound
    pub use_custom_file: bool,
    /// Path to selected Windows system sound
    #[serde(default)]
    pub system_sound_path: Option<String>,
    /// Path to custom WAV file
    pub custom_file_path: Option<String>,
}

impl Default for SoundConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            use_custom_file: false,
            system_sound_path: Some(r"C:\Windows\Media\Windows Notify Calendar.wav".to_string()),
            custom_file_path: None,
        }
    }
}

/// Popup overlay notification configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupConfig {
    /// Enable popup overlay notifications
    pub enabled: bool,
    /// Display duration in milliseconds
    pub display_duration_ms: u64,
}

impl Default for PopupConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            display_duration_ms: 3000,
        }
    }
}

/// Toast notification configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ToastConfig {
    /// Show a Windows toast notification
    pub enabled: bool,
}

impl Default for ToastConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Application configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Config file version for migrations
    pub version: u32,
    /// PTT hotkey configuration
    pub hotkey: HotkeyConfig,
    /// Selected audio device ID (None = default)
    pub audio_device_id: Option<String>,
    /// Detection parameters
    pub detection: DetectionConfig,
    /// Sound notification settings
    #[serde(default)]
    pub sound: SoundConfig,
    /// Popup overlay notification settings
    #[serde(default)]
    pub popup: PopupConfig,
    /// Toast notification settings
    pub toast: ToastConfig,
    /// Whether monitoring is enabled
    pub monitoring_enabled: bool,
    /// Start with Windows
    pub start_with_windows: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            hotkey: HotkeyConfig::default(),
            audio_device_id: None,
            detection: DetectionConfig::default(),
            sound: SoundConfig::default(),
            popup: PopupConfig::default(),
            toast: ToastConfig::default(),
            monitoring_enabled: true,
            start_with_windows: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_config_written_by_v0_1_0() {
        let json = r#"{
            "version": 1,
            "hotkey": { "virtual_key": 20, "display_name": "Caps Lock", "is_mouse_button": false },
            "audio_device_id": null,
            "detection": {
                "silence_threshold_db": -50.0,
                "grace_period_ms": 300,
                "sustained_silence_ms": 500,
                "notification_cooldown_ms": 5000
            },
            "notification_method": "toast",
            "sound": {
                "enabled": true,
                "use_custom_file": false,
                "system_sound": "exclamation",
                "system_sound_path": "C:\\Windows\\Media\\chimes.wav",
                "custom_file_path": null
            },
            "popup": { "enabled": false, "display_duration_ms": 3000 },
            "monitoring_enabled": true,
            "start_with_windows": false
        }"#;

        let config: AppConfig = serde_json::from_str(json).expect("v0.1.0 config loads");
        assert!(config.sound.enabled);
        assert_eq!(config.sound.system_sound_path.as_deref(), Some(r"C:\Windows\Media\chimes.wav"));
        assert!(!config.popup.enabled);
        assert!(config.toast.enabled, "files without a toast setting keep the toast on");
    }
}
