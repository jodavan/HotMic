use anyhow::{Context, Result};
use std::sync::OnceLock;
use windows::core::{w, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};

const APP_ID: &str = "HotMic.PTTMuteDetector";

/// Windows drops toasts from an app id that is not registered. An unpackaged app registers
/// its id and display name under HKCU\Software\Classes\AppUserModelId.
fn register_app_id() -> Result<()> {
    let subkey = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{APP_ID}"));
    let name: Vec<u16> = "HotMic".encode_utf16().chain(std::iter::once(0)).collect();
    let name_bytes: Vec<u8> = name.iter().flat_map(|c| c.to_le_bytes()).collect();
    unsafe {
        let mut key = HKEY::default();
        RegCreateKeyExW(HKEY_CURRENT_USER, &subkey, 0, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut key, None)
            .ok()
            .context("Failed to create the notification registration key")?;
        let set = RegSetValueExW(key, w!("DisplayName"), 0, REG_SZ, Some(&name_bytes));
        let _ = RegCloseKey(key);
        set.ok().context("Failed to set the notification display name")?;
    }
    Ok(())
}

/// Show a Windows toast notification
pub fn show_toast(title: &str, message: &str) -> Result<()> {
    static REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| register_app_id().map_err(|e| format!("{e:#}")))
        .clone()
        .map_err(anyhow::Error::msg)?;

    // Create XML for the toast
    let toast_xml = format!(
        r#"<toast duration="short">
            <visual>
                <binding template="ToastGeneric">
                    <text>{}</text>
                    <text>{}</text>
                </binding>
            </visual>
            <audio silent="true"/>
        </toast>"#,
        escape_xml(title),
        escape_xml(message)
    );

    let doc = XmlDocument::new().context("Failed to create XmlDocument")?;
    doc.LoadXml(&HSTRING::from(&toast_xml))
        .context("Failed to load toast XML")?;
    let toast = ToastNotification::CreateToastNotification(&doc).context("Failed to create toast")?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))
        .context("Failed to create toast notifier")?;
    notifier
        .Show(&toast)
        .context("Failed to show toast notification")?;

    log::info!("Toast notification shown: {} - {}", title, message);
    Ok(())
}

/// Show the mute warning notification
pub fn show_mute_warning() -> Result<()> {
    show_toast(
        "HotMic: Microphone Muted!",
        "Your PTT key is pressed but no audio is detected. Check if your mic is muted.",
    )
}

/// Escape special XML characters
fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
