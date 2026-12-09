use crate::{
    BuyConditionKind, BuyRuleVerdict, BuySignalOccurrenceId, CalendarDate, CalendarYear,
    ConditionCheck, ConditionOutcome, DayNumber, ExportHorizonOutcome, InstrumentId, KnownMarket,
    MonthNumber, Nanosecond, NumericInput, OffsetSeconds, OutcomeHorizon, Ratio,
    ResolvedRuleOutcome, ResolvedRuleOutcomeParts, RuleMeasurements, RuleOutcomeEntryBasis,
    RuleOutcomeExitKind, RuleOutcomeUnavailable, RuleResponseGroup, RuleShortfall,
    RuleSignalDirection, RuleSignalExportBundle, RuleSignalExportCount, RuleSignalExportEntry,
    RuleSignalExportEntryParts, RuleSignalExportEvidence, RuleSignalExportEvidenceParts,
    RuleSignalExportHorizon, RuleSignalExportSchema, RuleSignalKind, RuleSignalSnapshot,
    RuleSignalSnapshotId, RuleSignalSnapshotParts, RuleStopState, RuleVersion, SignalResponseKind,
    StoredRuleOutcomeState, Symbol, Timestamp, UnixSeconds, VolumeOutcome,
};

fn date(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn ts_on(day: CalendarDate, clock: (i64, i64, i64), offset: i32) -> Timestamp {
    let midnight = day
        .start_at_offset(OffsetSeconds::new(offset))
        .expect("자정");
    let extra = clock
        .0
        .saturating_mul(3_600_i64)
        .saturating_add(clock.1.saturating_mul(60_i64))
        .saturating_add(clock.2);
    Timestamp::from_parts(
        UnixSeconds::new(midnight.utc_seconds().as_i64().saturating_add(extra)),
        Nanosecond::new(0),
        OffsetSeconds::new(offset),
    )
    .expect("시각")
}

fn ratio(raw: &str) -> Ratio {
    Ratio::parse(&NumericInput::try_new(raw).expect("입력")).expect("비율")
}

fn full_measurements() -> RuleMeasurements {
    RuleMeasurements {
        close_to_ma60: Some(ratio("1.05")),
        ma20_to_ma60: Some(ratio("1.02")),
        close_to_year_high: Some(ratio("0.95")),
        relative_strength_20d: Some(ratio("0.04")),
        close_to_prior_20d_high: Some(ratio("1.01")),
        volume_ratio_5_to_60: Some(ratio("1.20")),
        stop_to_close: Some(ratio("0.91")),
    }
}

fn resolved_outcome(
    entry_basis: RuleOutcomeEntryBasis,
    exit_kind: RuleOutcomeExitKind,
) -> ResolvedRuleOutcome {
    ResolvedRuleOutcome::from_parts(ResolvedRuleOutcomeParts {
        entry_date: date(2026, 10, 2),
        exit_date: date(2026, 10, 12),
        entry_basis,
        exit_kind,
        net_return: ratio("0.025"),
        benchmark_return: ratio("0.005"),
        excess_return: ratio("0.020"),
        mae: ratio("0.015"),
    })
}

struct SnapSpec<'a> {
    snapshot_id: &'a str,
    instrument: &'a str,
    market: KnownMarket,
    symbol: &'a str,
    direction: RuleSignalDirection,
    raised_at: Timestamp,
}

fn sample_snapshot(spec: &SnapSpec<'_>) -> RuleSignalSnapshot {
    RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
        snapshot_id: RuleSignalSnapshotId::try_new(spec.snapshot_id).expect("스냅숏"),
        occurrence_id: Some(BuySignalOccurrenceId::try_new("occ-secret-99").expect("발생")),
        instrument: InstrumentId::try_new(spec.instrument).expect("종목식별자"),
        market: spec.market,
        symbol: Symbol::try_new(spec.symbol).expect("심볼"),
        direction: spec.direction,
        signal_date: date(2026, 10, 1),
        raised_at: spec.raised_at,
        rule_version: RuleVersion::try_new("0123456789abcdef").expect("버전"),
        buy_verdict: BuyRuleVerdict::Met,
        checks: vec![
            ConditionCheck::new(
                BuyConditionKind::CloseAboveLongAverage,
                ConditionOutcome::Met,
            ),
            ConditionCheck::new(
                BuyConditionKind::ShortAverageAboveLong,
                ConditionOutcome::Unmet,
            ),
            ConditionCheck::new(
                BuyConditionKind::NearYearHigh,
                ConditionOutcome::Undetermined(RuleShortfall::InsufficientBars),
            ),
            ConditionCheck::new(
                BuyConditionKind::IndexOutperformance,
                ConditionOutcome::Undetermined(RuleShortfall::MissingBenchmark),
            ),
            ConditionCheck::new(
                BuyConditionKind::SqueezeBreakout,
                ConditionOutcome::Undetermined(RuleShortfall::StaleBenchmark),
            ),
            ConditionCheck::new(
                BuyConditionKind::NoRiskDisclosure,
                ConditionOutcome::Undetermined(RuleShortfall::UnorderedBars),
            ),
        ],
        volume: VolumeOutcome::Normal,
        stop_state: RuleStopState::Holding,
        measurements: full_measurements(),
    })
}

fn assert_no_sensitive_tokens(text: &str) {
    for forbidden in [
        "snap-secret-123",
        "inst-secret-456",
        "occ-secret-99",
        "snapshot_id",
        "instrument_id",
        "occurrence_id",
        "proposal_id",
        "account_id",
        "account_number",
        "amount",
        "quantity",
    ] {
        assert!(
            !text.contains(forbidden),
            "forbidden token found: {forbidden}"
        );
    }
}

fn assert_entry_accessors(entry: &RuleSignalExportEntry, raised: Timestamp) {
    assert_eq!(entry.symbol().as_str(), "005930");
    assert_eq!(entry.market(), KnownMarket::Kr);
    assert_eq!(entry.signal_kind(), RuleSignalKind::B1);
    assert_eq!(entry.rule_version().as_str(), "0123456789abcdef");
    assert_eq!(entry.signal_date(), date(2026, 10, 1));
    assert_eq!(entry.raised_at(), raised);
    assert_eq!(entry.evidence().buy_verdict(), BuyRuleVerdict::Met);
    assert_eq!(entry.evidence().checks().len(), 6);
    assert_eq!(entry.evidence().volume(), VolumeOutcome::Normal);
    assert_eq!(entry.evidence().stop_state(), RuleStopState::Holding);
    assert_eq!(entry.evidence().measurements(), full_measurements());
    assert_eq!(entry.response(), RuleResponseGroup::Executed);
    let [five, twenty, sixty] = entry.outcomes();
    assert_eq!(five.horizon(), OutcomeHorizon::Five);
    assert_eq!(twenty.horizon(), OutcomeHorizon::Twenty);
    assert_eq!(sixty.horizon(), OutcomeHorizon::Sixty);
    assert_eq!(sixty.outcome(), ExportHorizonOutcome::Pending);
}

#[test]
fn export_excludes_sensitive_identifiers_and_serializes_all_horizons() {
    let raised = ts_on(date(2026, 10, 1), (15, 40, 0), 32_400);
    let generated = ts_on(date(2026, 10, 3), (12, 0, 0), 0);
    let snap = sample_snapshot(&SnapSpec {
        snapshot_id: "snap-secret-123",
        instrument: "inst-secret-456",
        market: KnownMarket::Kr,
        symbol: "005930",
        direction: RuleSignalDirection::Buy,
        raised_at: raised,
    });
    let entry = RuleSignalExportEntry::from_snapshot(
        &snap,
        Some(SignalResponseKind::Executed),
        &[
            (
                OutcomeHorizon::Five,
                StoredRuleOutcomeState::Resolved(resolved_outcome(
                    RuleOutcomeEntryBasis::NextTradingDayOpen,
                    RuleOutcomeExitKind::Matured,
                )),
            ),
            (
                OutcomeHorizon::Twenty,
                StoredRuleOutcomeState::Unavailable(RuleOutcomeUnavailable::MissingBars),
            ),
        ],
    );
    assert_entry_accessors(&entry, raised);

    let bundle = RuleSignalExportBundle::new(generated, vec![entry]);
    assert_eq!(bundle.schema_version(), RuleSignalExportSchema::V1);
    assert_eq!(bundle.generated_at(), generated);
    assert_eq!(bundle.entry_count(), RuleSignalExportCount::new(1));
    assert_eq!(bundle.entries().len(), 1);

    let json = bundle.to_json();
    let text = json.as_str();
    for expected in [
        "\"schema_version\":\"rule-signal-export-v1\"",
        "\"entry_count\":1",
        "\"symbol\":\"005930\"",
        "\"market\":\"kr\"",
        "\"signal_kind\":\"B1\"",
        "\"response\":\"executed\"",
        "\"5\":{\"status\":\"resolved\"",
        "\"20\":{\"status\":\"unavailable\",\"unavailable_reason\":\"missing_bars\"",
        "\"60\":{\"status\":\"pending\"",
        "\"generated_at\":\"2026-10-03T12:00:00Z\"",
        "\"raised_at\":\"2026-10-01T15:40:00+09:00\"",
    ] {
        assert!(
            text.contains(expected),
            "missing expected token: {expected}"
        );
    }
    assert_no_sensitive_tokens(text);
}

fn us_sell_entry(raised_us: Timestamp) -> RuleSignalExportEntry {
    RuleSignalExportEntry::from_parts(RuleSignalExportEntryParts {
        symbol: Symbol::try_new("AAPL").expect("심볼"),
        market: KnownMarket::Us,
        signal_kind: RuleSignalKind::from_direction(RuleSignalDirection::Sell),
        rule_version: RuleVersion::try_new("fedcba9876543210").expect("버전"),
        signal_date: date(2026, 10, 2),
        raised_at: raised_us,
        evidence: RuleSignalExportEvidence::from_parts(RuleSignalExportEvidenceParts {
            buy_verdict: BuyRuleVerdict::Unmet,
            checks: vec![
                ConditionCheck::new(
                    BuyConditionKind::CloseAboveLongAverage,
                    ConditionOutcome::Undetermined(RuleShortfall::CurrencyMismatch),
                ),
                ConditionCheck::new(
                    BuyConditionKind::ShortAverageAboveLong,
                    ConditionOutcome::Undetermined(RuleShortfall::ImplausibleBars),
                ),
            ],
            volume: VolumeOutcome::Spike,
            stop_state: RuleStopState::Breached,
            measurements: RuleMeasurements::default(),
        }),
        response: RuleResponseGroup::Skipped,
        outcomes: [
            RuleSignalExportHorizon::new(
                OutcomeHorizon::Five,
                ExportHorizonOutcome::Resolved(resolved_outcome(
                    RuleOutcomeEntryBasis::OpenAfterRaisedDay,
                    RuleOutcomeExitKind::Delisted,
                )),
            ),
            RuleSignalExportHorizon::new(
                OutcomeHorizon::Twenty,
                ExportHorizonOutcome::Unavailable(RuleOutcomeUnavailable::TradingHalt),
            ),
            RuleSignalExportHorizon::new(
                OutcomeHorizon::Sixty,
                ExportHorizonOutcome::Unavailable(RuleOutcomeUnavailable::MissingBenchmark),
            ),
        ],
    })
}

fn plain_entry(
    symbol: &str,
    market: KnownMarket,
    signal_kind: RuleSignalKind,
    signal_date: CalendarDate,
    raised_at: Timestamp,
) -> RuleSignalExportEntry {
    RuleSignalExportEntry::from_parts(RuleSignalExportEntryParts {
        symbol: Symbol::try_new(symbol).expect("심볼"),
        market,
        signal_kind,
        rule_version: RuleVersion::try_new("0000000000000001").expect("버전"),
        signal_date,
        raised_at,
        evidence: RuleSignalExportEvidence::from_parts(RuleSignalExportEvidenceParts {
            buy_verdict: BuyRuleVerdict::Unmet,
            checks: Vec::new(),
            volume: VolumeOutcome::Undetermined(RuleShortfall::InsufficientBars),
            stop_state: RuleStopState::Unavailable,
            measurements: RuleMeasurements::default(),
        }),
        response: RuleResponseGroup::Unanswered,
        outcomes: [
            RuleSignalExportHorizon::new(OutcomeHorizon::Five, ExportHorizonOutcome::Pending),
            RuleSignalExportHorizon::new(OutcomeHorizon::Twenty, ExportHorizonOutcome::Pending),
            RuleSignalExportHorizon::new(OutcomeHorizon::Sixty, ExportHorizonOutcome::Pending),
        ],
    })
}

fn snapshot_pair(raised_kr: Timestamp) -> (RuleSignalExportEntry, RuleSignalExportEntry) {
    let snap_b = sample_snapshot(&SnapSpec {
        snapshot_id: "snap-b",
        instrument: "inst-b",
        market: KnownMarket::Kr,
        symbol: "000660",
        direction: RuleSignalDirection::Buy,
        raised_at: raised_kr,
    });
    let entry_b = RuleSignalExportEntry::from_snapshot(
        &snap_b,
        None,
        &[(
            OutcomeHorizon::Sixty,
            StoredRuleOutcomeState::Unavailable(RuleOutcomeUnavailable::PriceDiscontinuity),
        )],
    );
    let snap_skipped = sample_snapshot(&SnapSpec {
        snapshot_id: "snap-skip",
        instrument: "inst-skip",
        market: KnownMarket::Kr,
        symbol: "005930",
        direction: RuleSignalDirection::Sell,
        raised_at: raised_kr,
    });
    let entry_skipped =
        RuleSignalExportEntry::from_snapshot(&snap_skipped, Some(SignalResponseKind::Skipped), &[]);
    (entry_skipped, entry_b)
}

fn sorting_entries() -> Vec<RuleSignalExportEntry> {
    let raised_kr = ts_on(date(2026, 10, 1), (15, 40, 0), 32_400);
    let raised_us = ts_on(date(2026, 10, 1), (1, 40, 0), -18_000);
    let raised_earlier = ts_on(date(2026, 10, 1), (0, 0, 0), 0);
    let (entry_skipped, entry_b) = snapshot_pair(raised_kr);
    vec![
        us_sell_entry(raised_us),
        entry_skipped,
        entry_b,
        plain_entry(
            "000660",
            KnownMarket::Kr,
            RuleSignalKind::S2,
            date(2026, 10, 1),
            raised_kr,
        ),
        plain_entry(
            "000660",
            KnownMarket::Kr,
            RuleSignalKind::B1,
            date(2026, 10, 1),
            raised_kr,
        ),
        plain_entry(
            "000660",
            KnownMarket::Us,
            RuleSignalKind::B1,
            date(2026, 10, 1),
            raised_kr,
        ),
        plain_entry(
            "000660",
            KnownMarket::Kr,
            RuleSignalKind::B1,
            date(2026, 9, 30),
            raised_kr,
        ),
        plain_entry(
            "ZZZ",
            KnownMarket::Us,
            RuleSignalKind::B1,
            date(2026, 10, 5),
            raised_earlier,
        ),
    ]
}

#[test]
fn export_covers_all_variants_sorting_and_empty_bundle() {
    let empty = RuleSignalExportBundle::new(ts_on(date(2026, 10, 3), (12, 0, 0), 0), Vec::new());
    assert_eq!(empty.entry_count(), RuleSignalExportCount::new(0));
    assert!(empty.to_json().as_str().contains("\"entries\":[]"));

    let bundle = RuleSignalExportBundle::new(
        ts_on(date(2026, 10, 3), (21, 0, 0), 32_400),
        sorting_entries(),
    );
    assert_eq!(bundle.entry_count(), RuleSignalExportCount::new(8));
    let sorted = bundle.entries();
    assert_eq!(sorted.first().expect("0").symbol().as_str(), "ZZZ");
    assert_eq!(sorted.get(1).expect("1").signal_date(), date(2026, 9, 30));
    assert_eq!(
        sorted.get(2).expect("2").rule_version().as_str(),
        "0000000000000001"
    );
    assert_eq!(
        sorted.get(3).expect("3").rule_version().as_str(),
        "0123456789abcdef"
    );

    let json = bundle.to_json();
    let text = json.as_str();
    for expected in [
        "\"market\":\"us\"",
        "\"signal_kind\":\"S2\"",
        "\"buy_verdict\":\"unmet\"",
        "\"currency_mismatch\"",
        "\"implausible_bars\"",
        "\"volume\":{\"status\":\"spike\",\"shortfall\":null}",
        "\"volume\":{\"status\":\"undetermined\",\"shortfall\":\"insufficient_bars\"}",
        "\"stop_state\":\"breached\"",
        "\"stop_state\":\"unavailable\"",
        "\"response\":\"skipped\"",
        "\"response\":\"unanswered\"",
        "\"entry_basis\":\"open_after_raised_day\"",
        "\"exit_kind\":\"delisted\"",
        "\"trading_halt\"",
        "\"missing_benchmark\"",
        "\"price_discontinuity\"",
        "-05:00\"",
        "\"close_to_ma60\":null",
    ] {
        assert!(
            text.contains(expected),
            "missing expected token: {expected}"
        );
    }
}
