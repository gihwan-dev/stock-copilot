use crate::tests::{Fixture, clock, key, runtime};
use crate::{BriefingStore, Database, DatabasePath};
use application::{
    AccountNotice, BriefingEntry, BriefingFailure, BriefingOutcome, BriefingRecord,
    BriefingRepository, BriefingSource, EvidenceNumber, MarketFigures, MarketNote, ReplyCause,
    ReplyConflict, StructuredBriefing, StructuredBriefingRepository,
};
use domain::{
    BriefingCauseKind, BriefingId, BriefingImportance, BriefingKind, BriefingRate, CalendarDate,
    CalendarYear, CauseCertainty, Currency, DayNumber, DisclosureSource, DisplayInstrumentName,
    FigureGap, HoldingFigures, ImportanceReason, InformationSource, Money, MonthNumber, Nanosecond,
    NewsSource, NormalizedUrl, NumericInput, OffsetSeconds, Ratio, RiskDisclosureKind, Symbol,
    Timestamp, TotalScope, UnixSeconds, UntrustedText,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(11),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn date(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn text(raw: &str) -> UntrustedText {
    UntrustedText::try_new(raw).expect("문구")
}

fn symbol(raw: &str) -> Symbol {
    Symbol::try_new(raw).expect("종목")
}

fn rate(raw: &str) -> Result<BriefingRate, FigureGap> {
    NumericInput::try_new(raw)
        .ok()
        .and_then(|input| Ratio::parse(&input).ok())
        .map(BriefingRate::from_ratio)
        .ok_or(FigureGap::Valuation)
}

fn number(value: usize) -> EvidenceNumber {
    EvidenceNumber::try_new(value).expect("번호")
}

const REASONS: [ImportanceReason; 13] = [
    ImportanceReason::RiskDisclosure(RiskDisclosureKind::RightsOffering),
    ImportanceReason::RiskDisclosure(RiskDisclosureKind::CapitalReduction),
    ImportanceReason::RiskDisclosure(RiskDisclosureKind::Inquiry),
    ImportanceReason::RiskDisclosure(RiskDisclosureKind::TradingHalt),
    ImportanceReason::RiskDisclosure(RiskDisclosureKind::Administrative),
    ImportanceReason::RiskDisclosure(RiskDisclosureKind::MaterialCorrection),
    ImportanceReason::LargeContribution,
    ImportanceReason::LargeMoveAndWeight,
    ImportanceReason::UnconfirmedMove,
    ImportanceReason::ExRights,
    ImportanceReason::ConflictingReports,
    ImportanceReason::NotableContribution,
    ImportanceReason::Routine,
];

const KINDS: [BriefingCauseKind; 6] = [
    BriefingCauseKind::Disclosure,
    BriefingCauseKind::Inquiry,
    BriefingCauseKind::ExDividend,
    BriefingCauseKind::News,
    BriefingCauseKind::Supply,
    BriefingCauseKind::Market,
];

fn full_entry() -> BriefingEntry {
    BriefingEntry {
        symbol: symbol("005930"),
        name: Some(DisplayInstrumentName::try_new("삼성전자").expect("이름")),
        summary: Some(text("잠정실적 발표 뒤 약세")),
        causes: KINDS
            .iter()
            .enumerate()
            .map(|(index, kind)| ReplyCause {
                kind: *kind,
                text: text("원인 문장"),
                certainty: if index % 2 == 0 {
                    CauseCertainty::Confirmed
                } else {
                    CauseCertainty::Candidate
                },
                evidence: vec![number(1), number(2)],
            })
            .collect(),
        conflicts: vec![ReplyConflict {
            first: number(1),
            second: number(2),
        }],
        figures: HoldingFigures::restore(
            symbol("005930"),
            rate("-0.012"),
            rate("-0.006"),
            rate("0.6"),
        ),
        importance: BriefingImportance::Warning,
        reason: ImportanceReason::LargeContribution,
        market: Some(domain::KnownMarket::Kr),
        coverage: application::EvidenceCoverage::Collected,
    }
}

fn bare_entry(code: &str, reason: ImportanceReason, gap: FigureGap) -> BriefingEntry {
    BriefingEntry {
        symbol: symbol(code),
        name: None,
        summary: None,
        causes: Vec::new(),
        conflicts: Vec::new(),
        figures: HoldingFigures::restore(symbol(code), Err(gap), Err(gap), Err(gap)),
        importance: match gap {
            FigureGap::DailyChange => BriefingImportance::Caution,
            FigureGap::ExchangeRate
            | FigureGap::Valuation
            | FigureGap::StaleAccount
            | FigureGap::MarketClosed
            | FigureGap::SessionUnknown => BriefingImportance::Reference,
        },
        reason,
        market: match gap {
            FigureGap::ExchangeRate => Some(domain::KnownMarket::Us),
            FigureGap::DailyChange | FigureGap::StaleAccount => Some(domain::KnownMarket::Kr),
            FigureGap::Valuation | FigureGap::MarketClosed | FigureGap::SessionUnknown => None,
        },
        coverage: application::EvidenceCoverage::Skipped,
    }
}

fn account_of(day: u8) -> AccountNotice {
    match day % 5 {
        0 => AccountNotice::NotConnected,
        1 => AccountNotice::Ready,
        2 => AccountNotice::NotReceived,
        3 => AccountNotice::SyncFailed,
        _ => AccountNotice::AccessBlocked,
    }
}

fn briefing(day: u8, total: Result<Money, FigureGap>) -> StructuredBriefing {
    let gaps = [
        FigureGap::DailyChange,
        FigureGap::ExchangeRate,
        FigureGap::Valuation,
        FigureGap::StaleAccount,
        FigureGap::MarketClosed,
        FigureGap::SessionUnknown,
    ];
    let mut entries = vec![full_entry()];
    entries.extend(
        REASONS
            .iter()
            .zip(gaps.iter().cycle())
            .enumerate()
            .map(|(index, (reason, gap))| bare_entry(&format!("A{index}"), *reason, *gap)),
    );
    StructuredBriefing {
        account: account_of(day),
        id: BriefingId::new(BriefingKind::ClosingReview, date(day)),
        finished_at: at(i64::from(day)),
        entries,
        market: vec![
            MarketNote {
                text: text("코스피가 올랐다"),
                evidence: vec![number(2)],
            },
            MarketNote {
                text: text("근거 없는 시장 이야기"),
                evidence: Vec::new(),
            },
        ],
        market_figures: match day % 3 {
            0 => MarketFigures::Unavailable,
            1 => MarketFigures::Listed(vec![
                text("시장: 코스피 2650.30 (+1.12%)"),
                text("시장: 원/달러 1385.20원 (0.00%)"),
            ]),
            _ => MarketFigures::NotIncluded,
        },
        total_daily: total,
        scope: if day.is_multiple_of(2) {
            TotalScope::Partial
        } else {
            TotalScope::Whole
        },
        sources: vec![
            BriefingSource {
                title: text("연합 기사"),
                url: Some(NormalizedUrl::try_new("https://example.com/n").expect("주소")),
                origin: InformationSource::News(NewsSource::Yonhap),
                observed_at: at(5),
            },
            BriefingSource {
                title: text("공시"),
                url: None,
                origin: InformationSource::Disclosure(DisclosureSource::Dart),
                observed_at: at(6),
            },
        ],
    }
}

fn krw(raw: &str) -> Money {
    Money::parse(&NumericInput::try_new(raw).expect("입력"), Currency::Krw).expect("금액")
}

#[test]
fn structured_briefings_survive_a_reopen_with_every_tag() {
    let fixture = Fixture::new();
    let path = DatabasePath::new(fixture.path());
    let rt = runtime();
    let db = Database::open(&path, &key(), &clock()).expect("open");
    let store = BriefingStore::new(&db);
    assert_eq!(
        rt.block_on(store.recent_structured()).expect("empty"),
        Vec::new()
    );
    let known = briefing(1, Ok(krw("-2200")));
    let gaps = [
        briefing(2, Err(FigureGap::DailyChange)),
        briefing(3, Err(FigureGap::ExchangeRate)),
        briefing(4, Err(FigureGap::Valuation)),
        briefing(5, Ok(krw("0"))),
    ];
    rt.block_on(store.save_structured(&known)).expect("save");
    for item in &gaps {
        rt.block_on(store.save_structured(item)).expect("save");
    }
    rt.block_on(db.close()).expect("close");
    let reopened = Database::open(&path, &key(), &clock()).expect("reopen");
    let reopened_store = BriefingStore::new(&reopened);
    let mut expected = vec![known];
    expected.extend(gaps);
    assert_eq!(
        rt.block_on(reopened_store.recent_structured())
            .expect("recent"),
        expected
    );
    rt.block_on(reopened.close()).expect("close");
}

#[test]
fn narrative_and_structured_rows_share_the_table_without_mixing() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("open");
    let rt = runtime();
    let store = BriefingStore::new(&db);
    let narrative = BriefingRecord {
        id: BriefingId::new(BriefingKind::Morning, date(1)),
        finished_at: at(1),
        outcome: BriefingOutcome::Completed {
            body: text("예전 마크다운 브리핑 [1]"),
            sources: Vec::new(),
        },
    };
    let rejected = BriefingRecord {
        id: BriefingId::new(BriefingKind::PreUsMarket, date(1)),
        finished_at: at(2),
        outcome: BriefingOutcome::Failed(BriefingFailure::FormatRejected),
    };
    let structured = briefing(1, Ok(krw("10")));
    rt.block_on(store.save(&narrative)).expect("save");
    rt.block_on(store.save(&rejected)).expect("save");
    rt.block_on(store.save_structured(&structured))
        .expect("save");
    assert_eq!(
        rt.block_on(store.recent()).expect("recent"),
        vec![narrative, rejected.clone()]
    );
    assert_eq!(
        rt.block_on(store.recent_structured()).expect("recent"),
        vec![structured.clone()]
    );
    assert_eq!(rt.block_on(store.find(&structured.id)).expect("find"), None);
    assert_eq!(
        rt.block_on(store.find(&rejected.id)).expect("find"),
        Some(rejected)
    );
    let replaced = BriefingRecord {
        id: structured.id,
        finished_at: at(9),
        outcome: BriefingOutcome::Failed(BriefingFailure::RateLimited),
    };
    rt.block_on(store.save(&replaced)).expect("replace");
    assert_eq!(
        rt.block_on(store.recent_structured()).expect("recent"),
        Vec::new()
    );
    let again = briefing(1, Err(FigureGap::Valuation));
    rt.block_on(store.save_structured(&again)).expect("again");
    assert_eq!(
        rt.block_on(store.recent_structured()).expect("recent"),
        vec![again]
    );
    assert_eq!(rt.block_on(store.recent()).expect("recent").len(), 2);
    rt.block_on(db.close()).expect("close");
}
