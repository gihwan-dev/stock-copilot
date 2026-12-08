use super::{
    Cached, DashboardCacheKey, READY_TTL_SECONDS, ResearchDetail, ResearchEntry, ResearchNotice,
    ResearchReason, ResearchSection, ResearchStatus, STALE_READY_TTL_SECONDS, SectionResolution,
    UiComparisonData, UiQuantComparisonRow, UiQuantRole, fallback_with_cache, inputs,
    recent_ready_section, refreshing_with_stale, resolve_section_with_store, stale_ready_section,
};
use crate::tests::support::{TestPorts, ports};
use application::{
    Clock, DashboardCache, DashboardCacheDocument, SystemFailure, SystemPort, SystemPortError,
    WriteCompleted,
};
use domain::{
    AccountId, AcquisitionPrice, BuyingPower, Currency, Holding, HoldingObservation, KnownMarket,
    Money, Nanosecond, NumericInput, OffsetSeconds, Portfolio, Quantity, Ratio, ReportedHolding,
    ResolvedOrderInstrument, Symbol, SyncOutcome, SyncRecord, Timestamp, UnixSeconds,
};
use std::sync::Arc;
use tauri::test::{mock_builder, mock_context, noop_assets};
use testkit_ports::memory::MemoryReply;
use tokio::sync::Mutex;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn money(raw: &str, currency: Currency) -> Money {
    Money::parse(&NumericInput::try_new(raw).expect("숫자"), currency).expect("금액")
}

fn portfolio_with_prices(
    first_qty: &str,
    first_val: &str,
    second_qty: &str,
    second_val: &str,
    observed_at: Timestamp,
) -> Portfolio {
    let make = |sym: &str, qty: &str, val: &str| {
        let instrument = ResolvedOrderInstrument::reported_by_broker(
            Symbol::try_new(sym).expect("종목"),
            KnownMarket::Kr,
        )
        .expect("주문종목");
        let reported = ReportedHolding::new(
            money(val, Currency::Krw),
            money("0", Currency::Krw),
            Ratio::parse(&NumericInput::try_new("0.01").expect("비율")).expect("수익률"),
        )
        .expect("평가");
        Holding::new(
            instrument,
            Quantity::parse(&NumericInput::try_new(qty).expect("수량")).expect("수량"),
            AcquisitionPrice::try_new(money("10000", Currency::Krw)).expect("매입가"),
            HoldingObservation::new(None, Some(reported), observed_at),
        )
        .expect("보유")
    };
    let cash = |currency| BuyingPower::new(money("0", currency), observed_at);
    Portfolio::new(
        vec![
            make("005930", first_qty, first_val),
            make("000660", second_qty, second_val),
        ],
        cash(Currency::Krw),
        cash(Currency::Usd),
    )
    .expect("포트폴리오")
}

#[derive(Default)]
struct StubStore {
    sections: Mutex<Vec<(DashboardCacheKey, DashboardCacheDocument)>>,
    fail_reads: bool,
}

impl DashboardCache for StubStore {
    async fn dashboard_section(
        &self,
        key: DashboardCacheKey,
    ) -> Result<Option<DashboardCacheDocument>, SystemPortError> {
        if self.fail_reads {
            return Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData,
            ));
        }
        Ok(self
            .sections
            .lock()
            .await
            .iter()
            .find(|(stored_key, _)| *stored_key == key)
            .map(|(_, payload)| payload.clone()))
    }

    async fn save_dashboard_section(
        &self,
        key: DashboardCacheKey,
        payload: DashboardCacheDocument,
    ) -> Result<WriteCompleted, SystemPortError> {
        let mut sections = self.sections.lock().await;
        if let Some((_, existing)) = sections
            .iter_mut()
            .find(|(stored_key, _)| *stored_key == key)
        {
            *existing = payload;
        } else {
            sections.push((key, payload));
        }
        Ok(WriteCompleted)
    }
}

fn ready_section_with_body() -> ResearchSection {
    ResearchSection {
        status: ResearchStatus::Ready,
        reason: None,
        as_of: Some(String::from("2026-12-08T08:30:00+09:00")),
        entries: vec![ResearchEntry {
            symbol: Some(String::from("005930")),
            body: String::from("어제 저장된 분석 본문"),
            display_name: Some(String::from("삼성전자")),
            detail: ResearchDetail::Available,
        }],
        sources: Vec::new(),
        notices: Vec::new(),
        comparison_rows: vec![UiQuantComparisonRow {
            symbol: String::from("000660"),
            display_name: String::from("SK하이닉스"),
            role: UiQuantRole::Candidate,
            detail: ResearchDetail::Available,
            data: UiComparisonData::KeyMissing,
            scores: None,
        }],
        layer_cards: Vec::new(),
    }
}

async fn book_for_portfolio(
    test_ports: &crate::ports::Ports<TestPorts>,
    account: i64,
    recorded_at: Timestamp,
    portfolio: Portfolio,
) -> Arc<inputs::Book> {
    let _selected = test_ports
        .saved_accounts
        .replace(vec![AccountId::new(account)]);
    test_ports
        .portfolios
        .script_latest()
        .push(MemoryReply::Return(Ok(Some(SyncRecord::new(
            recorded_at,
            SyncOutcome::Complete(portfolio),
        )))));
    inputs::holdings(test_ports)
        .await
        .expect("보유")
        .expect("책")
}

#[test]
fn stable_holdings_scope_ignores_observed_at_and_minor_price_ticks_but_tracks_quantity_and_5pp_buckets()
 {
    let test_ports = ports();
    tauri::async_runtime::block_on(async {
        let base = book_for_portfolio(
            &test_ports,
            1,
            at(1_700_000_000),
            portfolio_with_prices("10", "500000", "10", "500000", at(1_700_000_000)),
        )
        .await;
        let tick_later = book_for_portfolio(
            &test_ports,
            1,
            at(1_700_000_360),
            portfolio_with_prices("10.00", "501000", "10", "499000", at(1_700_000_360)),
        )
        .await;
        assert_eq!(base.holdings_scope, tick_later.holdings_scope);
        assert_eq!(
            inputs::scope_accounts(DashboardCacheKey::Holdings, &base.holdings_scope),
            Some(vec![1])
        );

        let quantity_changed = book_for_portfolio(
            &test_ports,
            1,
            at(1_700_000_400),
            portfolio_with_prices("11", "500000", "10", "500000", at(1_700_000_400)),
        )
        .await;
        assert_ne!(base.holdings_scope, quantity_changed.holdings_scope);

        let weight_bucket_shifted = book_for_portfolio(
            &test_ports,
            1,
            at(1_700_000_500),
            portfolio_with_prices("10", "600000", "10", "400000", at(1_700_000_500)),
        )
        .await;
        assert_ne!(base.holdings_scope, weight_bucket_shifted.holdings_scope);
    });
}

async fn assert_locked_storage_error(
    handle: &tauri::AppHandle<tauri::test::MockRuntime>,
    book_a: &inputs::Book,
    lock: Arc<Mutex<Option<Cached>>>,
) {
    let failing_store = StubStore {
        sections: Mutex::new(Vec::new()),
        fail_reads: true,
    };
    let SectionResolution::Done(storage_err_section) =
        resolve_section_with_store::<_, TestPorts, _>(
            handle,
            Some(&failing_store),
            DashboardCacheKey::Holdings,
            Some(book_a),
            lock,
        )
        .await
    else {
        panic!("저장소 오류 즉시 반환");
    };
    assert_eq!(storage_err_section.status, ResearchStatus::Failed);
    assert_eq!(
        storage_err_section.reason,
        Some(ResearchReason::StorageUnavailable)
    );
}

async fn assert_swr_and_concurrent_polling(
    handle: &tauri::AppHandle<tauri::test::MockRuntime>,
    store: &StubStore,
    book_a: &inputs::Book,
) {
    let lock = Arc::new(Mutex::new(None));
    let resolution = resolve_section_with_store::<_, TestPorts, _>(
        handle,
        Some(store),
        DashboardCacheKey::Holdings,
        Some(book_a),
        Arc::clone(&lock),
    )
    .await;
    let SectionResolution::NeedsRefresh {
        stale,
        guard: _guard,
        ..
    } = resolution
    else {
        panic!("만료 시 SWR 갱신 필요");
    };
    let preserved = stale.expect("직전 본문 보존");
    assert_eq!(preserved.entries.len(), 1);
    assert_eq!(preserved.comparison_rows.len(), 1);
    let refreshing = refreshing_with_stale(Some(preserved));
    assert_eq!(refreshing.status, ResearchStatus::Refreshing);
    assert_eq!(refreshing.reason, None);
    assert_eq!(refreshing.entries.len(), 1);
    assert_eq!(refreshing.comparison_rows.len(), 1);

    let concurrent = resolve_section_with_store::<_, TestPorts, _>(
        handle,
        Some(store),
        DashboardCacheKey::Holdings,
        Some(book_a),
        Arc::clone(&lock),
    )
    .await;
    let SectionResolution::Done(while_locked) = concurrent else {
        panic!("갱신 중 즉시 반환");
    };
    assert_eq!(while_locked.status, ResearchStatus::Refreshing);
    assert_eq!(while_locked.entries.len(), 1);
    assert_eq!(while_locked.comparison_rows.len(), 1);
    assert_locked_storage_error(handle, book_a, Arc::clone(&lock)).await;
}

async fn assert_isolation_and_seven_day_expiry(
    handle: &tauri::AppHandle<tauri::test::MockRuntime>,
    store: &StubStore,
    book_a: &inputs::Book,
    book_b: &inputs::Book,
    now: Timestamp,
) {
    let other_account = resolve_section_with_store::<_, TestPorts, _>(
        handle,
        Some(store),
        DashboardCacheKey::Holdings,
        Some(book_b),
        Arc::new(Mutex::new(None)),
    )
    .await;
    let SectionResolution::NeedsRefresh { stale: leaked, .. } = other_account else {
        panic!("타 계좌 갱신 필요");
    };
    assert!(leaked.is_none());

    let overnight_fallback = fallback_with_cache(
        Some(store),
        now,
        DashboardCacheKey::Holdings,
        &[1],
        inputs::InventoryFailure::SyncPending,
    )
    .await;
    assert_eq!(overnight_fallback.status, ResearchStatus::Ready);
    assert_eq!(overnight_fallback.entries.len(), 1);

    let too_old = Cached {
        scope: book_a.holdings_scope.clone(),
        at: now
            .utc_seconds()
            .as_i64()
            .saturating_sub(STALE_READY_TTL_SECONDS),
        section: ready_section_with_body(),
    };
    store
        .save_dashboard_section(
            DashboardCacheKey::Holdings,
            DashboardCacheDocument::new(serde_json::to_string(&too_old).expect("직렬화")),
        )
        .await
        .expect("오래된 캐시 저장");
    let expired_resolution = resolve_section_with_store::<_, TestPorts, _>(
        handle,
        Some(store),
        DashboardCacheKey::Holdings,
        Some(book_a),
        Arc::new(Mutex::new(None)),
    )
    .await;
    let SectionResolution::NeedsRefresh {
        stale: over_seven_days,
        ..
    } = expired_resolution
    else {
        panic!("7일 경과 시 갱신 필요");
    };
    assert!(over_seven_days.is_none());
}

#[test]
fn expired_ready_cache_within_seven_days_serves_swr_content_and_respects_account_isolation() {
    let test_ports = ports();
    let now = test_ports.clock.now();
    tauri::async_runtime::block_on(async {
        let book_a = book_for_portfolio(
            &test_ports,
            1,
            now,
            portfolio_with_prices("10", "500000", "10", "500000", now),
        )
        .await;
        let book_b = book_for_portfolio(
            &test_ports,
            2,
            now,
            portfolio_with_prices("10", "500000", "10", "500000", now),
        )
        .await;
        let app = mock_builder()
            .manage(test_ports)
            .build(mock_context(noop_assets()))
            .expect("시험 앱");
        let store = StubStore::default();
        let stale_at = now
            .utc_seconds()
            .as_i64()
            .saturating_sub(READY_TTL_SECONDS.saturating_add(3_600));
        let cached = Cached {
            scope: book_a.holdings_scope.clone(),
            at: stale_at,
            section: ready_section_with_body(),
        };
        store
            .save_dashboard_section(
                DashboardCacheKey::Holdings,
                DashboardCacheDocument::new(serde_json::to_string(&cached).expect("직렬화")),
            )
            .await
            .expect("저장");

        assert_swr_and_concurrent_polling(app.handle(), &store, &book_a).await;
        assert_isolation_and_seven_day_expiry(app.handle(), &store, &book_a, &book_b, now).await;
    });
}

#[test]
fn weight_bucket_rounding_boundaries_and_stable_holdings_scope_serialization_are_exact() {
    let encoded = inputs::stable_holdings_scope(
        "inv",
        &[
            (String::from("005930"), String::from("10"), Some(10_u32)),
            (String::from("000660"), String::from("5"), None),
        ],
    )
    .expect("직렬화");
    assert_eq!(
        encoded,
        r#"["inv",[["005930|10|10",0],["000660|5|none",0]]]"#
    );

    let test_ports = ports();
    let ts = at(1_700_000_000);
    tauri::async_runtime::block_on(async {
        let base_50_50 = book_for_portfolio(
            &test_ports,
            1,
            ts,
            portfolio_with_prices("10", "500000", "10", "500000", ts),
        )
        .await;
        let just_below_shift = book_for_portfolio(
            &test_ports,
            1,
            ts,
            portfolio_with_prices("10", "524900", "10", "475100", ts),
        )
        .await;
        let exact_upper_shift = book_for_portfolio(
            &test_ports,
            1,
            ts,
            portfolio_with_prices("10", "525000", "10", "475000", ts),
        )
        .await;
        let exact_lower_shift = book_for_portfolio(
            &test_ports,
            1,
            ts,
            portfolio_with_prices("10", "525100", "10", "474900", ts),
        )
        .await;

        assert_eq!(base_50_50.holdings_scope, just_below_shift.holdings_scope);
        assert!(base_50_50.holdings_scope.contains("005930|10|10"));
        assert!(base_50_50.holdings_scope.contains("000660|10|10"));
        assert_ne!(base_50_50.holdings_scope, exact_upper_shift.holdings_scope);
        assert!(exact_upper_shift.holdings_scope.contains("005930|10|11"));
        assert!(exact_upper_shift.holdings_scope.contains("000660|10|10"));
        assert_ne!(
            exact_upper_shift.holdings_scope,
            exact_lower_shift.holdings_scope
        );
        assert!(exact_lower_shift.holdings_scope.contains("005930|10|11"));
        assert!(exact_lower_shift.holdings_scope.contains("000660|10|9"));
    });
}

fn encode_cached(scope: &str, cached_at: i64, status: ResearchStatus) -> String {
    let mut section = ready_section_with_body();
    section.status = status;
    serde_json::to_string(&Cached {
        scope: scope.to_owned(),
        at: cached_at,
        section,
    })
    .expect("직렬화")
}

#[test]
fn stale_ready_section_enforces_seven_day_ttl_clock_rollback_and_economy_scope() {
    let test_ports = ports();
    let now = at(1_700_700_000);
    let now_unix = *now.utc_seconds().as_i64();
    tauri::async_runtime::block_on(async {
        let book_a = book_for_portfolio(
            &test_ports,
            1,
            now,
            portfolio_with_prices("10", "500000", "10", "500000", now),
        )
        .await;
        let check = |offset: i64| {
            let raw = encode_cached(
                &book_a.holdings_scope,
                now_unix.saturating_sub(offset),
                ResearchStatus::Ready,
            );
            stale_ready_section(Some(&raw), DashboardCacheKey::Holdings, Some(&book_a), now)
                .is_some()
        };
        assert!(check(0_i64));
        assert!(check(STALE_READY_TTL_SECONDS.saturating_sub(1_i64)));
        assert!(!check(STALE_READY_TTL_SECONDS));
        assert!(!check(STALE_READY_TTL_SECONDS.saturating_add(1_i64)));
        assert!(!check(-1_i64));

        let at_zero = encode_cached(&book_a.holdings_scope, now_unix, ResearchStatus::Ready);
        assert!(
            stale_ready_section(Some(&at_zero), DashboardCacheKey::Holdings, None, now).is_none()
        );
        let econ_ok = encode_cached("market", now_unix, ResearchStatus::Ready);
        let econ_wrong = encode_cached("other", now_unix, ResearchStatus::Ready);
        assert!(
            stale_ready_section(Some(&econ_ok), DashboardCacheKey::Economy, None, now).is_some()
        );
        assert!(
            stale_ready_section(Some(&econ_wrong), DashboardCacheKey::Economy, None, now).is_none()
        );
    });
}

#[test]
fn recent_ready_section_enforces_seven_day_ttl_empty_accounts_and_ready_status() {
    let test_ports = ports();
    let now = at(1_700_700_000);
    let now_unix = *now.utc_seconds().as_i64();
    tauri::async_runtime::block_on(async {
        let book_a = book_for_portfolio(
            &test_ports,
            1,
            now,
            portfolio_with_prices("10", "500000", "10", "500000", now),
        )
        .await;
        let check = |offset: i64| {
            let raw = encode_cached(
                &book_a.holdings_scope,
                now_unix.saturating_sub(offset),
                ResearchStatus::Ready,
            );
            recent_ready_section(Some(&raw), DashboardCacheKey::Holdings, &[1], now).is_some()
        };
        assert!(check(0_i64));
        assert!(check(STALE_READY_TTL_SECONDS.saturating_sub(1_i64)));
        assert!(!check(STALE_READY_TTL_SECONDS));
        assert!(!check(STALE_READY_TTL_SECONDS.saturating_add(1_i64)));
        assert!(!check(-1_i64));

        let at_zero = encode_cached(&book_a.holdings_scope, now_unix, ResearchStatus::Ready);
        assert!(
            recent_ready_section(Some(&at_zero), DashboardCacheKey::Holdings, &[], now).is_none()
        );
        for non_ready in [
            ResearchStatus::Empty,
            ResearchStatus::Failed,
            ResearchStatus::Refreshing,
        ] {
            let payload = encode_cached(&book_a.holdings_scope, now_unix, non_ready);
            assert!(
                stale_ready_section(
                    Some(&payload),
                    DashboardCacheKey::Holdings,
                    Some(&book_a),
                    now
                )
                .is_none()
            );
            assert!(
                recent_ready_section(Some(&payload), DashboardCacheKey::Holdings, &[1], now)
                    .is_none()
            );
        }
    });
}

#[test]
fn fallback_with_cache_separates_storage_failure_from_sync_failures() {
    let test_ports = ports();
    let now = at(1_700_700_000);
    let now_unix = *now.utc_seconds().as_i64();
    tauri::async_runtime::block_on(async {
        let book_a = book_for_portfolio(
            &test_ports,
            1,
            now,
            portfolio_with_prices("10", "500000", "10", "500000", now),
        )
        .await;
        let at_max_valid = encode_cached(
            &book_a.holdings_scope,
            now_unix.saturating_sub(STALE_READY_TTL_SECONDS.saturating_sub(1_i64)),
            ResearchStatus::Ready,
        );
        let store = StubStore::default();
        store
            .save_dashboard_section(
                DashboardCacheKey::Holdings,
                DashboardCacheDocument::new(at_max_valid),
            )
            .await
            .expect("저장");
        let storage_failed = fallback_with_cache(
            Some(&store),
            now,
            DashboardCacheKey::Holdings,
            &[1],
            inputs::InventoryFailure::StorageFailed,
        )
        .await;
        assert_eq!(storage_failed.status, ResearchStatus::Failed);
        assert_eq!(
            storage_failed.reason,
            Some(ResearchReason::StorageUnavailable)
        );
        let sync_failed = fallback_with_cache(
            Some(&store),
            now,
            DashboardCacheKey::Holdings,
            &[1],
            inputs::InventoryFailure::SyncFailed,
        )
        .await;
        assert_eq!(sync_failed.status, ResearchStatus::Ready);
        assert!(
            sync_failed
                .notices
                .contains(&ResearchNotice::PartialAccountSync)
        );
    });
}
