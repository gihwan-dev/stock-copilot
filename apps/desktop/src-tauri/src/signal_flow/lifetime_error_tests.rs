use application::{RetryDelay, SettingsRepository, SystemFailure, SystemPort, SystemPortError};
use domain::{
    HoursPermissionState, OrderPermission, ProposalLifetime, RiskAppetite, RiskSettings,
    SavedMarketOrderSetting, SpanSeconds, WeightCaps,
};
use testkit_ports::memory::{MemoryReply, MemorySettingsRepository};

use super::configured_proposal_lifetime;

#[test]
fn configured_proposal_lifetime_reads_stored_value_defaults_on_none_and_propagates_errors() {
    let store = MemorySettingsRepository::default();
    store
        .script_risk_settings()
        .push(MemoryReply::Return(Ok(None)));
    assert_eq!(
        tauri::async_runtime::block_on(configured_proposal_lifetime(&store)).expect("기본값"),
        ProposalLifetime::default()
    );

    let five_min = ProposalLifetime::try_new(SpanSeconds::new(300)).expect("5분");
    let custom = RiskSettings::new(
        OrderPermission::Disabled,
        SavedMarketOrderSetting::Disabled,
        HoursPermissionState::Disabled,
        WeightCaps::default(),
        RiskAppetite::Neutral,
    )
    .with_proposal_lifetime(five_min);
    store.script_store_risk_settings().push(MemoryReply::Memory);
    store.script_risk_settings().push(MemoryReply::Memory);
    tauri::async_runtime::block_on(store.store_risk_settings(&custom)).expect("저장");
    assert_eq!(
        tauri::async_runtime::block_on(configured_proposal_lifetime(&store)).expect("저장값"),
        five_min
    );

    let unavailable = SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    );
    store
        .script_risk_settings()
        .push(MemoryReply::Return(Err(unavailable)));
    assert_eq!(
        tauri::async_runtime::block_on(configured_proposal_lifetime(&store))
            .expect_err("오류 전파")
            .failure(),
        SystemFailure::Unavailable(RetryDelay::Unknown)
    );
}
