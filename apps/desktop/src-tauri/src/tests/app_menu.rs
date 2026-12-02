use crate::platform::app_menu::{AppMenuCommand, command_of, reload_entry};

#[test]
fn the_view_menu_offers_a_command_r_screen_reload() {
    let entry = reload_entry();
    assert_eq!(entry.label, "새로 고침");
    assert_eq!(entry.accelerator, "CmdOrCtrl+R");
    assert_eq!(entry.parent, "View");
    assert_eq!(entry.command, AppMenuCommand::ReloadScreen);
    assert_eq!(command_of(entry.id), Some(AppMenuCommand::ReloadScreen));
    assert_eq!(command_of("sync-now"), None);
    assert_eq!(command_of(""), None);
}
