use super::{
    GetSettingsRequest, SettingsQueryScope, UiOrderPermission, UiToggleState, get_settings,
};
use crate::ipc::{ai_settings::UiBudgetPercent, state::ScreenState};
use crate::platform::autostart::{AutostartPort, LaunchAgentAutostart, LoginItemsSetup};
use std::path::PathBuf;
use testkit_ports::memory::MemoryReply;

#[test]
fn unreadable_optional_metadata_preserves_the_settings_view() {
    tauri::async_runtime::block_on(async {
        let ports = crate::tests::support::ports();
        ports
            .settings
            .script_profile()
            .push(MemoryReply::Return(Ok(None)));
        ports
            .settings
            .script_risk_settings()
            .push(MemoryReply::Return(Ok(None)));
        for _ in 0_u8..3 {
            ports
                .secrets
                .script_load()
                .push(MemoryReply::Return(Ok(None)));
        }
        let agent =
            LaunchAgentAutostart::new(PathBuf::from("Cargo.toml/unreadable.plist"), PathBuf::new());
        let _invalid = agent.current().expect_err("파일 아래의 경로");
        let app = tauri::test::mock_builder()
            .manage(ScreenState::from_ports(&ports))
            .manage(LoginItemsSetup {
                port: agent,
                data_dir: PathBuf::new(),
            })
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("조립");
        let view = get_settings(
            app.handle().clone(),
            GetSettingsRequest {
                scope: SettingsQueryScope::All,
            },
        )
        .await
        .expect("설정");
        assert_eq!(view.order_enabled, UiOrderPermission::Off);
        assert_eq!(view.ai_budget_percent, UiBudgetPercent::Seventy);
        assert_eq!(view.auto_start_at_login, UiToggleState::Off);
    });
}

#[test]
fn unreadable_saved_budget_uses_seventy_percent() {
    let failure = application::SystemPortError::new(
        application::SystemPort::Repository,
        application::SystemFailure::InvalidData,
    );
    assert_eq!(super::saved_budget(Err(failure)), UiBudgetPercent::Seventy);
}
