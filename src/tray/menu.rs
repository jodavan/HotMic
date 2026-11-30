use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, CheckMenuItem};

/// Menu item IDs
pub mod menu_ids {
    pub const TOGGLE_MONITORING: &str = "toggle_monitoring";
    pub const SETTINGS: &str = "settings";
    pub const ABOUT: &str = "about";
    pub const EXIT: &str = "exit";
}

/// Menu action to be handled by the app
#[derive(Debug, Clone)]
pub enum MenuAction {
    ToggleMonitoring,
    Settings,
    About,
    Exit,
    None,
}

/// Create the tray context menu. Returns the menu and its monitoring check item.
pub fn create_menu(monitoring_enabled: bool) -> anyhow::Result<(Menu, CheckMenuItem)> {
    let menu = Menu::new();

    // Monitoring toggle
    let monitoring_item = CheckMenuItem::with_id(
        menu_ids::TOGGLE_MONITORING,
        "Monitoring",
        true,
        monitoring_enabled,
        None,
    );
    menu.append(&monitoring_item)?;

    menu.append(&PredefinedMenuItem::separator())?;

    // Settings opens the full settings window
    let settings_item = MenuItem::with_id(menu_ids::SETTINGS, "Settings...", true, None);
    menu.append(&settings_item)?;

    // About
    let about_item = MenuItem::with_id(menu_ids::ABOUT, "About", true, None);
    menu.append(&about_item)?;

    menu.append(&PredefinedMenuItem::separator())?;

    // Exit
    let exit_item = MenuItem::with_id(menu_ids::EXIT, "Exit", true, None);
    menu.append(&exit_item)?;

    Ok((menu, monitoring_item))
}

/// Parse menu event into action
pub fn parse_menu_event(event: &MenuEvent) -> MenuAction {
    match event.id().0.as_str() {
        menu_ids::TOGGLE_MONITORING => MenuAction::ToggleMonitoring,
        menu_ids::SETTINGS => MenuAction::Settings,
        menu_ids::ABOUT => MenuAction::About,
        menu_ids::EXIT => MenuAction::Exit,
        _ => MenuAction::None,
    }
}
