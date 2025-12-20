use anyhow::{Context, Result};
use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

/// Show a Windows toast notification
pub fn show_toast(title: &str, message: &str) -> Result<()> {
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

    unsafe {
        // Parse the XML
        let doc = XmlDocument::new().context("Failed to create XmlDocument")?;
        doc.LoadXml(&HSTRING::from(&toast_xml))
            .context("Failed to load toast XML")?;

        // Create notification
        let toast =
            ToastNotification::CreateToastNotification(&doc).context("Failed to create toast")?;

        // Get notifier for our app
        // Use a generic app ID (Windows Terminal's) for development
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(
            "HotMic.PTTMuteDetector",
        ))
        .or_else(|_| {
            // Fallback to default notifier
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(
                "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe",
            ))
        })
        .context("Failed to create toast notifier")?;

        // Show the toast
        notifier
            .Show(&toast)
            .context("Failed to show toast notification")?;
    }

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
