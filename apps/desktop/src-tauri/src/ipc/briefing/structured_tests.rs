use std::sync::Arc;

use application::{
    AccountNotice, BriefingEntry, BriefingFailure, BriefingOutcome, BriefingRecord, BriefingSource,
    EvidenceNumber, MarketFigures, MarketNote, ReplyCause, ReplyConflict, StructuredBriefing,
    SystemFailure, SystemPort, SystemPortError,
};
use domain::{
    BriefingCauseKind, BriefingId, BriefingImportance, BriefingKind, BriefingRate, CalendarDate,
    CalendarYear, CauseCertainty, Currency, DayNumber, DisplayInstrumentName, FigureGap,
    HoldingFigures, ImportanceReason, InformationSource, Money, MonthNumber, Nanosecond,
    NumericInput, OffsetSeconds, Ratio, RiskDisclosureKind, Symbol, Timestamp, TotalScope,
    UnixSeconds, UntrustedText,
};

use super::super::error::IpcErrorKind;
use super::super::portfolio::{UiCurrency, UiDirection};
use super::super::state::BoxFuture;
use super::{
    BriefingHistory, BriefingIpcState, UiBriefingAccount, UiBriefingFailure, UiBriefingImportance,
    UiBriefingMarket, UiBriefingStatus, UiCauseCertainty, UiCauseKind, UiEvidenceCoverage,
    UiFigureState, UiImportanceReason, UiMarketFiguresState, UiTotalScope, load_briefings_view,
    map_entry, to_combined_briefings_view,
};

fn date(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(day),
    )
    .expect("date")
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("timestamp")
}

fn text(value: &str) -> UntrustedText {
    UntrustedText::try_new(value).expect("text")
}

fn symbol(value: &str) -> Symbol {
    Symbol::try_new(value).expect("symbol")
}

fn rate(value: &str) -> BriefingRate {
    BriefingRate::from_ratio(
        Ratio::parse(&NumericInput::try_new(value).expect("input")).expect("ratio"),
    )
}

fn number(value: usize) -> EvidenceNumber {
    EvidenceNumber::try_new(value).expect("number")
}

fn cause(kind: BriefingCauseKind, certainty: CauseCertainty, cited: &[usize]) -> ReplyCause {
    ReplyCause {
        kind,
        text: text("원인 문장"),
        certainty,
        evidence: cited.iter().copied().map(number).collect(),
    }
}

fn entry(
    code: &str,
    importance: BriefingImportance,
    reason: ImportanceReason,
    figures: HoldingFigures,
) -> BriefingEntry {
    BriefingEntry {
        symbol: symbol(code),
        name: None,
        summary: None,
        causes: Vec::new(),
        conflicts: Vec::new(),
        figures,
        importance,
        reason,
        market: Some(domain::KnownMarket::Kr),
        coverage: application::EvidenceCoverage::Collected,
    }
}

fn samsung() -> BriefingEntry {
    BriefingEntry {
        name: Some(DisplayInstrumentName::try_new("삼성전자").expect("name")),
        summary: Some(text("잠정실적 발표 뒤 약세")),
        causes: vec![
            cause(BriefingCauseKind::News, CauseCertainty::Confirmed, &[1, 2]),
            cause(BriefingCauseKind::Supply, CauseCertainty::Candidate, &[2]),
        ],
        conflicts: vec![ReplyConflict {
            first: number(2),
            second: number(3),
        }],
        ..entry(
            "005930",
            BriefingImportance::Warning,
            ImportanceReason::LargeContribution,
            HoldingFigures::restore(
                symbol("005930"),
                Ok(rate("-0.012")),
                Ok(rate("-0.006")),
                Ok(rate("0.6")),
            ),
        )
    }
}

fn gaps(code: &str) -> HoldingFigures {
    HoldingFigures::restore(
        symbol(code),
        Err(FigureGap::DailyChange),
        Err(FigureGap::ExchangeRate),
        Err(FigureGap::Valuation),
    )
}

fn structured(day: u8, seconds: i64, total: Result<Money, FigureGap>) -> StructuredBriefing {
    StructuredBriefing {
        account: AccountNotice::Ready,
        id: BriefingId::new(BriefingKind::ClosingReview, date(day)),
        finished_at: at(seconds),
        entries: vec![
            samsung(),
            entry(
                "000660",
                BriefingImportance::Caution,
                ImportanceReason::UnconfirmedMove,
                HoldingFigures::restore(
                    symbol("000660"),
                    Ok(rate("0.035")),
                    Ok(rate("0")),
                    Ok(rate("0.3")),
                ),
            ),
            entry(
                "AAPL",
                BriefingImportance::Reference,
                ImportanceReason::Routine,
                gaps("AAPL"),
            ),
            entry(
                "MSFT",
                BriefingImportance::Reference,
                ImportanceReason::Routine,
                gaps("MSFT"),
            ),
        ],
        market: vec![MarketNote {
            text: text("코스피가 올랐다"),
            evidence: vec![number(3)],
        }],
        market_figures: MarketFigures::Listed(vec![text("시장: 코스피 2650.30 (+1.12%)")]),
        total_daily: total,
        scope: TotalScope::Whole,
        sources: vec![
            BriefingSource {
                title: text("기사 하나"),
                url: None,
                origin: InformationSource::Web,
                observed_at: at(seconds),
            };
            3
        ],
    }
}

fn krw(value: &str) -> Money {
    Money::parse(&NumericInput::try_new(value).expect("input"), Currency::Krw).expect("money")
}

const DEC_2_1600_KST: i64 = 1_796_194_800;

#[test]
fn structured_briefing_maps_counts_figures_and_reasons_for_display() {
    let view = to_combined_briefings_view(&[], &[structured(2, DEC_2_1600_KST, Ok(krw("-2200")))]);
    let latest = view.latest.expect("latest");
    assert_eq!(latest.status, UiBriefingStatus::Completed);
    assert_eq!(latest.failure, UiBriefingFailure::None);
    assert_eq!(latest.body, "");
    let cited = &latest.sources;
    assert_eq!(cited.len(), 3);
    assert_eq!(cited[2].cite, "3");
    let digest = latest.digest.expect("digest");
    assert_eq!(digest.warning_count, "1");
    assert_eq!(digest.caution_count, "1");
    assert_eq!(digest.reference_count, "2");
    assert_eq!(digest.total.state, UiFigureState::Known);
    assert_eq!(digest.total.direction, UiDirection::Down);
    let total = digest.total.amount.expect("total");
    assert_eq!(total.amount, "-2200");
    assert_eq!(total.currency, UiCurrency::Krw);
    let first = &digest.entries[0];
    assert_eq!(first.symbol, "005930");
    assert_eq!(first.name, "삼성전자");
    assert_eq!(first.importance, UiBriefingImportance::Warning);
    assert_eq!(first.reason, UiImportanceReason::LargeContribution);
    assert_eq!(first.change.state, UiFigureState::Known);
    assert_eq!(first.change.percent, "-1.20");
    assert_eq!(first.change.direction, UiDirection::Down);
    assert_eq!(first.contribution.percent, "-0.60");
    assert_eq!(first.contribution.direction, UiDirection::Down);
    assert_eq!(first.weight.percent, "60.00");
    assert_eq!(first.weight.direction, UiDirection::Up);
    assert_eq!(first.summary, "잠정실적 발표 뒤 약세");
    assert_eq!(first.evidence_count, "3");
    assert_eq!(first.causes[0].kind, UiCauseKind::News);
    assert_eq!(first.causes[0].certainty, UiCauseCertainty::Confirmed);
    assert_eq!(first.causes[0].text, "원인 문장");
    assert_eq!(first.causes[0].cites, vec!["1", "2"]);
    assert_eq!(first.causes[1].kind, UiCauseKind::Supply);
    assert_eq!(first.causes[1].certainty, UiCauseCertainty::Candidate);
    assert_eq!(first.conflicts[0].first, "2");
    assert_eq!(first.conflicts[0].second, "3");
    let second = &digest.entries[1];
    assert_eq!(second.name, "000660");
    assert_eq!(second.importance, UiBriefingImportance::Caution);
    assert_eq!(second.reason, UiImportanceReason::UnconfirmedMove);
    assert_eq!(second.change.direction, UiDirection::Up);
    assert_eq!(second.contribution.direction, UiDirection::Flat);
    assert_eq!(second.summary, "");
    assert_eq!(second.evidence_count, "0");
    let missing = &digest.entries[2];
    assert_eq!(missing.importance, UiBriefingImportance::Reference);
    assert_eq!(missing.change.state, UiFigureState::NoDailyChange);
    assert_eq!(missing.change.percent, "");
    assert_eq!(missing.change.direction, UiDirection::Flat);
    assert_eq!(missing.contribution.state, UiFigureState::NoExchangeRate);
    assert_eq!(missing.weight.state, UiFigureState::NoValuation);
    assert_eq!(digest.market[0].text, "코스피가 올랐다");
    assert_eq!(digest.market[0].cites, vec!["3"]);
}

fn risk_reasons() -> Vec<(ImportanceReason, UiImportanceReason)> {
    vec![
        (
            ImportanceReason::RiskDisclosure(RiskDisclosureKind::RightsOffering),
            UiImportanceReason::RightsOffering,
        ),
        (
            ImportanceReason::RiskDisclosure(RiskDisclosureKind::CapitalReduction),
            UiImportanceReason::CapitalReduction,
        ),
        (
            ImportanceReason::RiskDisclosure(RiskDisclosureKind::Inquiry),
            UiImportanceReason::Inquiry,
        ),
        (
            ImportanceReason::RiskDisclosure(RiskDisclosureKind::TradingHalt),
            UiImportanceReason::TradingHalt,
        ),
        (
            ImportanceReason::RiskDisclosure(RiskDisclosureKind::Administrative),
            UiImportanceReason::Administrative,
        ),
        (
            ImportanceReason::RiskDisclosure(RiskDisclosureKind::MaterialCorrection),
            UiImportanceReason::MaterialCorrection,
        ),
    ]
}

fn rule_reasons() -> Vec<(ImportanceReason, UiImportanceReason)> {
    vec![
        (
            ImportanceReason::LargeContribution,
            UiImportanceReason::LargeContribution,
        ),
        (
            ImportanceReason::LargeMoveAndWeight,
            UiImportanceReason::LargeMove,
        ),
        (
            ImportanceReason::UnconfirmedMove,
            UiImportanceReason::UnconfirmedMove,
        ),
        (ImportanceReason::ExRights, UiImportanceReason::ExRights),
        (
            ImportanceReason::ConflictingReports,
            UiImportanceReason::ConflictingReports,
        ),
        (
            ImportanceReason::NotableContribution,
            UiImportanceReason::NotableContribution,
        ),
        (ImportanceReason::Routine, UiImportanceReason::Routine),
    ]
}

fn cause_kinds() -> Vec<(BriefingCauseKind, UiCauseKind)> {
    vec![
        (BriefingCauseKind::Disclosure, UiCauseKind::Disclosure),
        (BriefingCauseKind::Inquiry, UiCauseKind::Inquiry),
        (BriefingCauseKind::ExDividend, UiCauseKind::ExDividend),
        (BriefingCauseKind::News, UiCauseKind::News),
        (BriefingCauseKind::Supply, UiCauseKind::Supply),
        (BriefingCauseKind::Market, UiCauseKind::Market),
    ]
}

#[test]
fn every_reason_and_cause_kind_has_its_own_code() {
    let reasons: Vec<_> = risk_reasons().into_iter().chain(rule_reasons()).collect();
    let kinds = cause_kinds();
    let mut briefing = structured(2, DEC_2_1600_KST, Err(FigureGap::ExchangeRate));
    briefing.entries = reasons
        .iter()
        .map(|(reason, _)| entry("AAPL", BriefingImportance::Reference, *reason, gaps("AAPL")))
        .collect();
    briefing.entries[0].causes = kinds
        .iter()
        .map(|(kind, _)| cause(*kind, CauseCertainty::Candidate, &[1]))
        .collect();
    let digest = to_combined_briefings_view(&[], &[briefing])
        .latest
        .expect("latest")
        .digest
        .expect("digest");
    assert_eq!(
        digest
            .entries
            .iter()
            .map(|item| item.reason)
            .collect::<Vec<_>>(),
        reasons.iter().map(|(_, ui)| *ui).collect::<Vec<_>>()
    );
    assert_eq!(
        digest.entries[0]
            .causes
            .iter()
            .map(|item| item.kind)
            .collect::<Vec<_>>(),
        kinds.iter().map(|(_, ui)| *ui).collect::<Vec<_>>()
    );
    assert_eq!(digest.total.state, UiFigureState::NoExchangeRate);
    assert_eq!(digest.total.amount, None);
    assert_eq!(digest.total.direction, UiDirection::Flat);
    assert_eq!(digest.warning_count, "0");
}

#[test]
fn total_gaps_keep_their_reason() {
    for (gap, expected) in [
        (FigureGap::DailyChange, UiFigureState::NoDailyChange),
        (FigureGap::Valuation, UiFigureState::NoValuation),
        (FigureGap::StaleAccount, UiFigureState::StaleAccount),
        (FigureGap::MarketClosed, UiFigureState::MarketClosed),
        (FigureGap::SessionUnknown, UiFigureState::SessionUnknown),
    ] {
        let digest = to_combined_briefings_view(&[], &[structured(2, DEC_2_1600_KST, Err(gap))])
            .latest
            .expect("latest")
            .digest
            .expect("digest");
        assert_eq!(digest.total.state, expected);
    }
}

#[test]
fn market_figures_and_total_scope_reach_the_screen_with_their_state() {
    let table = [
        (
            MarketFigures::Listed(vec![text("시장: 코스피 2650.30 (+1.12%)")]),
            TotalScope::Whole,
            UiMarketFiguresState::Listed,
            UiTotalScope::Whole,
            vec!["시장: 코스피 2650.30 (+1.12%)"],
        ),
        (
            MarketFigures::Unavailable,
            TotalScope::Partial,
            UiMarketFiguresState::Unavailable,
            UiTotalScope::Partial,
            Vec::new(),
        ),
        (
            MarketFigures::NotIncluded,
            TotalScope::Whole,
            UiMarketFiguresState::NotIncluded,
            UiTotalScope::Whole,
            Vec::new(),
        ),
    ];
    for (market_figures, scope, state, total_scope, lines) in table {
        let stored = StructuredBriefing {
            market_figures,
            scope,
            ..structured(2, DEC_2_1600_KST, Ok(krw("-2200")))
        };
        let view = to_combined_briefings_view(&[], &[stored]);
        let digest = view.latest.expect("latest").digest.expect("digest");
        assert_eq!(digest.market_figures.state, state);
        assert_eq!(digest.market_figures.lines, lines);
        assert_eq!(digest.total_scope, total_scope);
    }
}

#[test]
fn the_account_notice_reaches_the_screen() {
    for (account, expected) in [
        (AccountNotice::Ready, UiBriefingAccount::Ready),
        (AccountNotice::NotReceived, UiBriefingAccount::NotReceived),
        (AccountNotice::SyncFailed, UiBriefingAccount::SyncFailed),
        (
            AccountNotice::AccessBlocked,
            UiBriefingAccount::AccessBlocked,
        ),
        (AccountNotice::NotConnected, UiBriefingAccount::NotConnected),
    ] {
        let stored = StructuredBriefing {
            account,
            ..structured(2, DEC_2_1600_KST, Ok(krw("-2200")))
        };
        let view = to_combined_briefings_view(&[], &[stored]);
        let digest = view.latest.expect("latest").digest.expect("digest");
        assert_eq!(digest.account, expected);
    }
}

#[test]
fn entries_carry_their_market_and_evidence_coverage() {
    for (market, coverage, expected) in [
        (
            Some(domain::KnownMarket::Kr),
            application::EvidenceCoverage::Collected,
            (UiBriefingMarket::Kr, UiEvidenceCoverage::Collected),
        ),
        (
            Some(domain::KnownMarket::Us),
            application::EvidenceCoverage::Skipped,
            (UiBriefingMarket::Us, UiEvidenceCoverage::Skipped),
        ),
        (
            None,
            application::EvidenceCoverage::Collected,
            (UiBriefingMarket::Other, UiEvidenceCoverage::Collected),
        ),
    ] {
        let mapped = map_entry(&BriefingEntry {
            market,
            coverage,
            ..entry(
                "AAPL",
                BriefingImportance::Reference,
                ImportanceReason::Routine,
                gaps("AAPL"),
            )
        });
        assert_eq!((mapped.market, mapped.coverage), expected);
    }
}

#[test]
fn stored_markdown_and_structured_briefings_are_listed_together_by_time() {
    let markdown = BriefingRecord {
        id: BriefingId::new(BriefingKind::Morning, date(1)),
        finished_at: at(DEC_2_1600_KST - 100_000),
        outcome: BriefingOutcome::Completed {
            body: text("예전 마크다운 브리핑 [1]"),
            sources: Vec::new(),
        },
    };
    let rejected = BriefingRecord {
        id: BriefingId::new(BriefingKind::PreUsMarket, date(2)),
        finished_at: at(DEC_2_1600_KST + 100),
        outcome: BriefingOutcome::Failed(BriefingFailure::FormatRejected),
    };
    let view = to_combined_briefings_view(
        &[markdown, rejected],
        &[structured(2, DEC_2_1600_KST, Ok(krw("0")))],
    );
    let latest = view.latest.expect("latest");
    assert_eq!(latest.status, UiBriefingStatus::Failed);
    assert_eq!(latest.failure, UiBriefingFailure::Format);
    assert_eq!(latest.digest, None);
    assert_eq!(view.past.len(), 2);
    assert_eq!(view.past[0].finished_at, "2026-12-02T16:00:00+09:00");
    let digest = view.past[0].digest.as_ref().expect("digest");
    assert_eq!(digest.total.direction, UiDirection::Flat);
    assert_eq!(view.past[1].body, "예전 마크다운 브리핑 [1]");
    assert_eq!(view.past[1].digest, None);
}

struct BothHistory {
    structured: Result<Vec<StructuredBriefing>, SystemPortError>,
}

impl BriefingHistory for BothHistory {
    fn recent(&self) -> BoxFuture<'_, Result<Vec<BriefingRecord>, SystemPortError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn recent_structured(&self) -> BoxFuture<'_, Result<Vec<StructuredBriefing>, SystemPortError>> {
        let value = self.structured.clone();
        Box::pin(async move { value })
    }
}

struct OldHistory;

impl BriefingHistory for OldHistory {
    fn recent(&self) -> BoxFuture<'_, Result<Vec<BriefingRecord>, SystemPortError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

#[test]
fn loading_reads_structured_history_and_reports_its_failure() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let loaded = runtime
        .block_on(load_briefings_view(&BriefingIpcState::new(Arc::new(
            BothHistory {
                structured: Ok(vec![structured(2, DEC_2_1600_KST, Ok(krw("1")))]),
            },
        ))))
        .expect("view");
    assert_eq!(
        loaded
            .latest
            .expect("latest")
            .digest
            .expect("digest")
            .total
            .direction,
        UiDirection::Up
    );
    let failed = runtime
        .block_on(load_briefings_view(&BriefingIpcState::new(Arc::new(
            BothHistory {
                structured: Err(SystemPortError::new(
                    SystemPort::Repository,
                    SystemFailure::Unavailable(application::RetryDelay::Unknown),
                )),
            },
        ))))
        .expect_err("failure");
    assert_ne!(failed.kind, IpcErrorKind::Bug);
    let empty = runtime
        .block_on(load_briefings_view(&BriefingIpcState::new(Arc::new(
            OldHistory,
        ))))
        .expect("view");
    assert_eq!(empty.latest, None);
}
