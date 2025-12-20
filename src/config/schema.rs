use serde::{Deserialize, Serialize};

/// Virtual key code for PTT hotkey
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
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

/// Notification method preference
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NotificationMethod {
    #[default]
    Toast,
    Balloon,
    IconFlash,
}

/// System sound type for notifications
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SystemSound {
    #[default]
    Exclamation,
    Asterisk,
    Hand,
    Question,
}

/// Sound notification configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundConfig {
    /// Enable sound notifications
    pub enabled: bool,
    /// Use custom WAV file instead of system sound
    pub use_custom_file: bool,
    /// System sound to use when use_custom_file is false (deprecated, use system_sound_path)
    #[serde(default)]
    pub system_sound: SystemSound,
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
            system_sound: SystemSound::default(),
            system_sound_path: Some(r"C:\Windows\Media\Windows Notify Calendar.wav".to_string()),
            custom_file_path: None,
        }
    }
}

/// Popup overlay notification configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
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

/// Application configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// Config file version for migrations
    pub version: u32,
    /// PTT hotkey configuration
    pub hotkey: HotkeyConfig,
    /// Selected audio device ID (None = default)
    pub audio_device_id: Option<String>,
    /// Detection parameters
    pub detection: DetectionConfig,
    /// Notification method
    pub notification_method: NotificationMethod,
    /// Sound notification settings
    #[serde(default)]
    pub sound: SoundConfig,
    /// Popup overlay notification settings
    #[serde(default)]
    pub popup: PopupConfig,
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
            notification_method: NotificationMethod::default(),
            sound: SoundConfig::default(),
            popup: PopupConfig::default(),
            monitoring_enabled: true,
            start_with_windows: false,
        }
    }
}
