use super::{UiComparisonData, UiLayerStatus, UiMacroFactorKind, UiQuantRole, deterministic};
use crate::holdings_link::InstrumentDirectory;
use crate::tests::support::ports;
use application::{FundamentalsReading, MacroFactorKind, MacroFactorLevel, MacroFactorReading};
use domain::{
    Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, MacroFactorZScores, MonthNumber,
    Nanosecond, OffsetSeconds, Timestamp, UnixSeconds,
};
use tauri::Manager;
use tauri::test::{mock_builder, mock_context, noop_assets};

fn now() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_796_000_000),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn amount(text: &str) -> Amount {
    Amount::parse(&AmountInput::new(text)).expect("금액")
}

fn level(kind: MacroFactorKind, latest: &str, z_score: &str) -> MacroFactorLevel {
    MacroFactorLevel {
        kind,
        latest: amount(latest),
        as_of: CalendarDate::from_parts(
            CalendarYear::new(2026_i32),
            MonthNumber::new(12),
            DayNumber::new(4),
        )
        .expect("날짜"),
        z_score: amount(z_score),
    }
}

#[test]
fn macro_card_shows_fetched_levels_and_never_turns_missing_series_into_neutral() {
    let ready = MacroFactorReading::Ready {
        factors: MacroFactorZScores {
            long_rate: amount("1.2"),
            usd_krw: amount("0.4"),
            oil_price: amount("-0.3"),
            kr_exports: None,
            credit_vix: amount("2.1"),
        },
        levels: vec![
            level(MacroFactorKind::LongRate, "4.60", "1.234"),
            level(MacroFactorKind::UsdKrw, "1389.5", "0.4"),
            level(MacroFactorKind::OilPrice, "71.2", "-0.3"),
            level(MacroFactorKind::Volatility, "18.4", "2.1"),
        ],
    };
    let card = deterministic::economy_card(ready, &[], &[], None);
    assert_eq!(card.factors.len(), 4_usize);
    let first = card.factors.first().expect("장기 금리");
    assert_eq!(first.kind, UiMacroFactorKind::LongRate);
    assert_eq!(first.latest, "4.60");
    assert_eq!(first.z_score, "1.23");
    assert_eq!(first.as_of, "2026-12-04");
    assert_ne!(card.status, UiLayerStatus::MacroKeyMissing);
    assert_ne!(card.status, UiLayerStatus::MacroUnavailable);
    let keyless = deterministic::economy_card(MacroFactorReading::NotConfigured, &[], &[], None);
    assert_eq!(keyless.status, UiLayerStatus::MacroKeyMissing);
    assert!(keyless.factors.is_empty());
    let failed = deterministic::economy_card(MacroFactorReading::Unavailable, &[], &[], None);
    assert_eq!(failed.status, UiLayerStatus::MacroUnavailable);
    assert!(failed.factors.is_empty());
}

#[test]
fn fundamentals_gaps_map_to_distinct_missing_data_states() {
    assert_eq!(
        deterministic::fundamentals_gap(&FundamentalsReading::NotConfigured),
        Some(UiComparisonData::KeyMissing)
    );
    assert_eq!(
        deterministic::fundamentals_gap(&FundamentalsReading::NoData),
        Some(UiComparisonData::NoFinancials)
    );
    assert_eq!(
        deterministic::fundamentals_gap(&FundamentalsReading::Unavailable),
        Some(UiComparisonData::FetchFailed)
    );
}

#[test]
fn keyless_app_shows_missing_data_rows_and_key_missing_macro_card_without_invented_numbers() {
    let master = testkit_ports::estimate_fixtures::sample_master().expect("합성 종목 마스터");
    let symbol = master.row().symbol.clone();
    let app = mock_builder()
        .manage(ports())
        .manage(InstrumentDirectory::default())
        .build(mock_context(noop_assets()))
        .expect("시험 앱");
    app.state::<InstrumentDirectory>()
        .replace(std::slice::from_ref(&master));
    let test_ports = ports();
    tauri::async_runtime::block_on(async {
        let rows = deterministic::build_candidate_comparison_rows(
            app.handle(),
            &test_ports,
            None,
            &[symbol.clone(), symbol.clone()],
            now(),
        )
        .await;
        assert_eq!(rows.len(), 1_usize);
        let row = rows.first().expect("후보");
        assert_eq!(row.symbol, symbol.as_str());
        assert_eq!(row.role, UiQuantRole::Candidate);
        assert_eq!(row.data, UiComparisonData::KeyMissing);
        assert!(row.scores.is_none());
        let empty = deterministic::build_candidate_comparison_rows(
            app.handle(),
            &test_ports,
            None,
            &[],
            now(),
        )
        .await;
        assert!(empty.is_empty());
        let (cards, _) =
            deterministic::build_economy_card(&test_ports, &[], &[symbol], None, now()).await;
        let card = cards.first().expect("거시 카드");
        assert_eq!(card.status, UiLayerStatus::MacroKeyMissing);
        assert!(card.factors.is_empty());
        assert_eq!(card.held_count, 1_u32);
    });
}
