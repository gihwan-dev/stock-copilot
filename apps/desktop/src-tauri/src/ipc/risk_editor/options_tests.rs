use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use application::{
    CheckOrderRateLimit, Clock, OrderRateLimitWriter, OrderRateRepository, RiskChangeConfirmation,
    SystemPortError, WriteCompleted,
};
use domain::{
    HourlyOrderLimit, Nanosecond, OffsetSeconds, OrderCount, OrderRateDecision, Timestamp,
    UnixSeconds,
};
use testkit_ports::memory::MemoryReply;

use super::{
    UiCardExpiry, UiExcludableType, UiInstrumentCap, UiOrderCountLimit, UiOrderSettingsDraft,
    UiProfileDraft, UiProfileHorizon, UiProfileRiskAppetite, UiRiskRejection, UiRiskSaveKind,
    UiSectorCap, UiSwitch, load_risk_view, load_risk_view_with_rates, save_order,
    save_order_with_rates, save_profile,
};
use crate::ipc::settings::load_settings_view;
use crate::ipc::state::ScreenState;
use crate::ports::Ports;
use crate::tests::support::TestPorts;

struct FixedClock(Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

#[derive(Default)]
struct MemoryRateStore {
    limit: AtomicU32,
}

impl MemoryRateStore {
    fn stored(&self) -> Option<HourlyOrderLimit> {
        let raw = self.limit.load(Ordering::Relaxed);
        if raw == 0 {
            None
        } else {
            HourlyOrderLimit::try_new(OrderCount::new(raw)).ok()
        }
    }
}

impl OrderRateRepository for MemoryRateStore {
    fn hourly_limit(
        &self,
    ) -> impl Future<Output = Result<Option<HourlyOrderLimit>, SystemPortError>> + Send {
        std::future::ready(Ok(self.stored()))
    }

    fn recent_submission_times(
        &self,
        _since: Timestamp,
    ) -> impl Future<Output = Result<Vec<Timestamp>, SystemPortError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
}

impl OrderRateLimitWriter for MemoryRateStore {
    fn store_hourly_limit(
        &self,
        limit: HourlyOrderLimit,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        self.limit.store(*limit.limit().as_u32(), Ordering::Relaxed);
        std::future::ready(Ok(WriteCompleted))
    }
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn ports_with(confirmations: Vec<RiskChangeConfirmation>) -> Ports<TestPorts> {
    let base = crate::tests::support::ports();
    let ports = Ports {
        presence: Arc::new(testkit_ports::ScriptedPresence::new([], confirmations)),
        ..base
    };
    for _ in 0_u8..16_u8 {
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
    ports
}

fn profile_draft(excluded_types: Vec<UiExcludableType>) -> UiProfileDraft {
    UiProfileDraft {
        horizon: UiProfileHorizon::WeeksToMonths,
        risk_appetite: UiProfileRiskAppetite::Neutral,
        instrument_cap: UiInstrumentCap::Twenty,
        sector_cap: UiSectorCap::Forty,
        excluded_types,
    }
}

#[test]
fn preferred_exclusion_saves_reads_back_and_counts_in_settings_view() {
    let ports = ports_with(Vec::new());
    let state = ScreenState::from_ports(&ports);
    let outcome = tauri::async_runtime::block_on(save_profile(
        &state,
        &profile_draft(vec![UiExcludableType::Etf, UiExcludableType::Preferred]),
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
    assert_eq!(summary.excluded_security_type_count, 3);
}

#[test]
fn five_minute_card_expiry_saves_and_updates_settings_view_while_fifteen_is_rejected() {
    let ports = ports_with(Vec::new());
    let state = ScreenState::from_ports(&ports);
    let saved = tauri::async_runtime::block_on(save_order(
        &state,
        &UiOrderSettingsDraft {
            market_orders: UiSwitch::Off,
            hours_horizon: UiSwitch::Off,
            card_expiry: UiCardExpiry::Five,
            order_count_limit: UiOrderCountLimit::Off,
        },
    ))
    .expect("5분 저장");
    assert_eq!(saved.kind, UiRiskSaveKind::Saved);

    let view = tauri::async_runtime::block_on(load_risk_view(&state)).expect("읽기");
    assert_eq!(view.order.card_expiry, UiCardExpiry::Five);

    let summary = tauri::async_runtime::block_on(load_settings_view(&state)).expect("요약");
    assert_eq!(summary.card_expiry_minutes, 5);

    let rejected = tauri::async_runtime::block_on(save_order(
        &state,
        &UiOrderSettingsDraft {
            market_orders: UiSwitch::Off,
            hours_horizon: UiSwitch::Off,
            card_expiry: UiCardExpiry::Fifteen,
            order_count_limit: UiOrderCountLimit::Off,
        },
    ))
    .expect("15분 거부");
    assert_eq!(rejected.kind, UiRiskSaveKind::Rejected);
    assert_eq!(rejected.rejection, UiRiskRejection::UnsupportedOrderSetting);
}

#[test]
fn denied_order_settings_confirmation_writes_nothing_to_hourly_limit() {
    let ports = ports_with(vec![RiskChangeConfirmation::Denied]);
    let state = ScreenState::from_ports(&ports);
    let rates = MemoryRateStore::default();
    let denied = tauri::async_runtime::block_on(save_order_with_rates(
        &state,
        Some(&rates),
        &UiOrderSettingsDraft {
            market_orders: UiSwitch::On,
            hours_horizon: UiSwitch::Off,
            card_expiry: UiCardExpiry::Five,
            order_count_limit: UiOrderCountLimit::Three,
        },
    ))
    .expect("거부 응답");
    assert_eq!(denied.kind, UiRiskSaveKind::Declined);
    assert_eq!(rates.stored(), None);
}

#[test]
fn order_count_limit_persists_and_enforces_rate_check() {
    let ports = ports_with(Vec::new());
    let state = ScreenState::from_ports(&ports);
    let rates = MemoryRateStore::default();
    let saved = tauri::async_runtime::block_on(save_order_with_rates(
        &state,
        Some(&rates),
        &UiOrderSettingsDraft {
            market_orders: UiSwitch::Off,
            hours_horizon: UiSwitch::Off,
            card_expiry: UiCardExpiry::Five,
            order_count_limit: UiOrderCountLimit::Three,
        },
    ))
    .expect("저장 응답");
    assert_eq!(saved.kind, UiRiskSaveKind::Saved);

    let view = tauri::async_runtime::block_on(load_risk_view_with_rates(&state, Some(&rates)))
        .expect("조회");
    assert_eq!(view.order.card_expiry, UiCardExpiry::Five);
    assert_eq!(view.order.order_count_limit, UiOrderCountLimit::Three);

    let expected_limit = HourlyOrderLimit::try_new(OrderCount::new(3)).expect("3건");
    assert_eq!(rates.stored(), Some(expected_limit));
    let clock = FixedClock(at(1_760_000_000));
    let decision =
        tauri::async_runtime::block_on(CheckOrderRateLimit::new(&rates, &clock).evaluate())
            .expect("속도 평가");
    assert_eq!(
        decision,
        OrderRateDecision::Allowed {
            remaining: OrderCount::new(3),
        }
    );
}
