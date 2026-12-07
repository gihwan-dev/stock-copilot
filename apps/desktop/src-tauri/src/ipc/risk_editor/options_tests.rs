use std::sync::{Arc, RwLock};

use application::{
    EventBusBuilder, EventSubscriber, RiskChangeConfirmation, SettingsRepository, SubscriberFailure,
};
use domain::{
    DomainEvent, DomainEventKind, HourlyOrderLimit, InvestorProfile, NumericInput, OrderCount,
    ProfileWeight, Ratio, WeightCaps,
};
use testkit_ports::memory::MemoryReply;

use super::{
    UiCardExpiry, UiExcludableType, UiInstrumentCap, UiOrderCountLimit, UiOrderSettingsDraft,
    UiProfileDraft, UiProfileHorizon, UiProfileRiskAppetite, UiRiskRejection, UiRiskSaveKind,
    UiSectorCap, UiSwitch, load_risk_view, save_order, save_profile,
};
use crate::ipc::settings::load_settings_view;
use crate::ipc::state::ScreenState;
use crate::ports::Ports;
use crate::tests::support::TestPorts;

struct EventCollector(Arc<RwLock<Vec<DomainEvent>>>);

impl EventSubscriber for EventCollector {
    fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
        self.0
            .write()
            .map_err(|_error| SubscriberFailure::Unavailable)?
            .push(event.clone());
        Ok(())
    }
}

fn ports_with(
    confirmations: Vec<RiskChangeConfirmation>,
) -> (Ports<TestPorts>, Arc<RwLock<Vec<DomainEvent>>>) {
    let base = crate::tests::support::ports();
    let collected = Arc::new(RwLock::new(Vec::new()));
    let mut bus_builder = EventBusBuilder::default();
    bus_builder.subscribe(
        std::collections::BTreeSet::from([DomainEventKind::SettingsChanged]),
        EventCollector(Arc::clone(&collected)),
    );
    let ports = Ports {
        presence: Arc::new(testkit_ports::ScriptedPresence::new([], confirmations)),
        events: Arc::new(bus_builder.build()),
        ..base
    };
    for _ in 0_u8..24_u8 {
        ports
            .secrets
            .script_load()
            .push(MemoryReply::Return(Ok(None)));
        ports.settings.script_profile().push(MemoryReply::Memory);
        ports
            .settings
            .script_risk_settings()
            .push(MemoryReply::Memory);
        ports
            .settings
            .script_store_profile()
            .push(MemoryReply::Memory);
        ports
            .settings
            .script_store_risk_settings()
            .push(MemoryReply::Memory);
    }
    (ports, collected)
}

fn profile_draft(
    instrument_cap: UiInstrumentCap,
    excluded_types: Vec<UiExcludableType>,
) -> UiProfileDraft {
    UiProfileDraft {
        horizon: UiProfileHorizon::WeeksToMonths,
        risk_appetite: UiProfileRiskAppetite::Neutral,
        instrument_cap,
        sector_cap: UiSectorCap::Forty,
        excluded_types,
    }
}

fn order_draft(
    card_expiry: UiCardExpiry,
    order_count_limit: UiOrderCountLimit,
) -> UiOrderSettingsDraft {
    UiOrderSettingsDraft {
        market_orders: UiSwitch::Off,
        hours_horizon: UiSwitch::Off,
        card_expiry,
        order_count_limit,
    }
}

#[test]
fn preferred_exclusion_saves_reads_back_and_counts_as_two_groups_in_settings_view() {
    let (ports, _) = ports_with(Vec::new());
    let state = ScreenState::from_ports(&ports);
    let outcome = tauri::async_runtime::block_on(save_profile(
        &state,
        &profile_draft(
            UiInstrumentCap::Twenty,
            vec![UiExcludableType::Etf, UiExcludableType::Preferred],
        ),
    ))
    .expect("저장");
    assert_eq!(outcome.kind, UiRiskSaveKind::Saved);
    assert_eq!(outcome.rejection, UiRiskRejection::None);

    let view = tauri::async_runtime::block_on(load_risk_view(&state)).expect("읽기");
    assert_eq!(
        view.profile.excluded_types,
        vec![UiExcludableType::Etf, UiExcludableType::Preferred]
    );

    let summary = tauri::async_runtime::block_on(load_settings_view(&state)).expect("요약");
    assert_eq!(summary.excluded_security_type_count, 2);
}

#[test]
fn warning_ratio_clamps_to_lower_instrument_cap() {
    let (ports, _) = ports_with(Vec::new());
    let cap_20 = ProfileWeight::try_new(
        Ratio::parse(&NumericInput::try_new("0.20").expect("입력")).expect("비율"),
    )
    .expect("상한");
    let warn_15 = ProfileWeight::try_new(
        Ratio::parse(&NumericInput::try_new("0.15").expect("입력")).expect("비율"),
    )
    .expect("주의");
    let sector_40 = ProfileWeight::try_new(
        Ratio::parse(&NumericInput::try_new("0.40").expect("입력")).expect("비율"),
    )
    .expect("섹터");
    let seeded = InvestorProfile::default()
        .with_weight_caps(WeightCaps::try_new(cap_20, warn_15, sector_40).expect("한도"));
    tauri::async_runtime::block_on(ports.settings.store_profile(&seeded)).expect("시드");
    let state = ScreenState::from_ports(&ports);
    let outcome = tauri::async_runtime::block_on(save_profile(
        &state,
        &profile_draft(UiInstrumentCap::Ten, Vec::new()),
    ))
    .expect("저장");
    assert_eq!(outcome.kind, UiRiskSaveKind::Saved);
    let summary = tauri::async_runtime::block_on(load_settings_view(&state)).expect("요약");
    assert_eq!(summary.instrument_cap_percent, "10");
    assert_eq!(summary.instrument_warning_percent, "10");
}

#[test]
fn five_minute_card_expiry_saves_and_updates_settings_view_while_fifteen_is_rejected() {
    let (ports, _) = ports_with(Vec::new());
    let state = ScreenState::from_ports(&ports);
    let saved = tauri::async_runtime::block_on(save_order(
        &state,
        &order_draft(UiCardExpiry::Five, UiOrderCountLimit::Off),
    ))
    .expect("5분 저장");
    assert_eq!(saved.kind, UiRiskSaveKind::Saved);

    let view = tauri::async_runtime::block_on(load_risk_view(&state)).expect("읽기");
    assert_eq!(view.order.card_expiry, UiCardExpiry::Five);

    let summary = tauri::async_runtime::block_on(load_settings_view(&state)).expect("요약");
    assert_eq!(summary.card_expiry_minutes, 5);

    let rejected = tauri::async_runtime::block_on(save_order(
        &state,
        &order_draft(UiCardExpiry::Fifteen, UiOrderCountLimit::Off),
    ))
    .expect("15분 거부");
    assert_eq!(rejected.kind, UiRiskSaveKind::Rejected);
    assert_eq!(rejected.rejection, UiRiskRejection::UnsupportedOrderSetting);
}

#[test]
fn order_count_limit_round_trips_canonically_and_requires_confirmation_on_relax() {
    let (ports, events) = ports_with(vec![
        RiskChangeConfirmation::Denied,
        RiskChangeConfirmation::Confirmed,
    ]);
    let state = ScreenState::from_ports(&ports);
    let initial = tauri::async_runtime::block_on(load_risk_view(&state)).expect("초기 조회");
    assert_eq!(initial.order.order_count_limit, UiOrderCountLimit::Off);

    let tighter = tauri::async_runtime::block_on(save_order(
        &state,
        &order_draft(UiCardExpiry::Ten, UiOrderCountLimit::Three),
    ))
    .expect("3건 축소");
    assert_eq!(tighter.kind, UiRiskSaveKind::Saved);
    assert_eq!(
        tauri::async_runtime::block_on(load_risk_view(&state))
            .expect("재조회")
            .order
            .order_count_limit,
        UiOrderCountLimit::Three
    );
    let same = tauri::async_runtime::block_on(save_order(
        &state,
        &order_draft(UiCardExpiry::Ten, UiOrderCountLimit::Three),
    ))
    .expect("동일 저장");
    assert_eq!(same.kind, UiRiskSaveKind::Unchanged);

    let denied = tauri::async_runtime::block_on(save_order(
        &state,
        &order_draft(UiCardExpiry::Ten, UiOrderCountLimit::Off),
    ))
    .expect("완화 거부");
    assert_eq!(denied.kind, UiRiskSaveKind::Declined);
    assert_eq!(
        tauri::async_runtime::block_on(ports.settings.risk_settings())
            .expect("위험 조회")
            .expect("유지")
            .hourly_order_limit(),
        HourlyOrderLimit::try_new(OrderCount::new(3)).expect("3건")
    );

    let relaxed = tauri::async_runtime::block_on(save_order(
        &state,
        &order_draft(UiCardExpiry::Ten, UiOrderCountLimit::Off),
    ))
    .expect("완화 승인");
    assert_eq!(relaxed.kind, UiRiskSaveKind::Saved);
    assert_eq!(
        tauri::async_runtime::block_on(load_risk_view(&state))
            .expect("기본 복귀 조회")
            .order
            .order_count_limit,
        UiOrderCountLimit::Off
    );
    let alias = tauri::async_runtime::block_on(save_order(
        &state,
        &order_draft(UiCardExpiry::Ten, UiOrderCountLimit::Ten),
    ))
    .expect("10건 별칭");
    assert_eq!(alias.kind, UiRiskSaveKind::Unchanged);
    assert_eq!(events.read().expect("이벤트").len(), 2_usize);
}
