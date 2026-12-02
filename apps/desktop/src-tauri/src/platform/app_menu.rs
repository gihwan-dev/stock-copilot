use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu};
use tauri::{App, AppHandle, Manager, Runtime};

use crate::platform::menu_bar::sync_now;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadMenuState {
    Installed,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMenuCommand {
    ReloadScreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppMenuEntry {
    pub command: AppMenuCommand,
    pub id: &'static str,
    pub label: &'static str,
    pub accelerator: &'static str,
    pub parent: &'static str,
}

#[must_use]
pub const fn reload_entry() -> AppMenuEntry {
    AppMenuEntry {
        command: AppMenuCommand::ReloadScreen,
        id: "reload-screen",
        label: "새로 고침",
        accelerator: "CmdOrCtrl+R",
        parent: "View",
    }
}

#[must_use]
pub fn command_of(id: &str) -> Option<AppMenuCommand> {
    let entry = reload_entry();
    (id == entry.id).then_some(entry.command)
}

fn view_menu<R: Runtime>(menu: &Menu<R>) -> tauri::Result<Option<Submenu<R>>> {
    for item in menu.items()? {
        if let MenuItemKind::Submenu(submenu) = item
            && submenu.text()? == reload_entry().parent
        {
            return Ok(Some(submenu));
        }
    }
    Ok(None)
}

pub fn add_reload<R: Runtime, M: Manager<R>>(
    manager: &M,
    menu: &Menu<R>,
) -> tauri::Result<ReloadMenuState> {
    let Some(view) = view_menu(menu)? else {
        return Ok(ReloadMenuState::Missing);
    };
    let entry = reload_entry();
    let reload = MenuItem::with_id(
        manager,
        entry.id,
        entry.label,
        true,
        Some(entry.accelerator),
    )?;
    view.insert(&reload, 0)?;
    view.insert(&PredefinedMenuItem::separator(manager)?, 1)?;
    Ok(ReloadMenuState::Installed)
}

pub fn reload_screen<R: Runtime>(app: &AppHandle<R>) -> Result<(), tauri::Error> {
    sync_now(app);
    app.get_webview_window("main")
        .ok_or_else(|| tauri::Error::AssetNotFound("main-window".into()))?
        .reload()
}

#[must_use]
pub fn install<R: Runtime>(app: &App<R>) -> ReloadMenuState {
    let state = match app.menu().map(|menu| add_reload(app, &menu)) {
        Some(Ok(ReloadMenuState::Installed)) => ReloadMenuState::Installed,
        Some(Ok(ReloadMenuState::Missing) | Err(_)) | None => ReloadMenuState::Missing,
    };
    if state == ReloadMenuState::Installed {
        app.on_menu_event(|handle, event| {
            if command_of(event.id().as_ref()) == Some(AppMenuCommand::ReloadScreen) {
                let _reloaded = reload_screen(handle);
            }
        });
    }
    state
}
