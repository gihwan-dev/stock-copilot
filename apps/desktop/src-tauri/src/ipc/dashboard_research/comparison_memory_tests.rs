use super::UiComparisonData;
use super::deterministic::{
    GatherMode, GatherPlan, GatheredTarget, gather_comparison, rows_from_gathered,
};
use crate::holdings_link::{DirectoryEntry, InstrumentDirectory};
use crate::unavailable::Unavailable;
use application::{
    DataAvailability, FinancialFact, FinancialStatement, Fundamentals, InformationError, ResetTime,
};
use domain::{
    CalendarDate, CommonShare, Currency, DisplayInstrumentName, InstrumentId, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds, QuantPositionRole, Symbol,
    Timestamp, TradingSuspension, UnixSeconds,
};
use std::sync::RwLock;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn kr_master(code: &str, name: &str, common_share: CommonShare) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new(code).expect("종목"),
        instrument_id: InstrumentId::try_new(&format!("kr-{code}")).expect("식별자"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: at(1_796_000_000),
    })
    .expect("국내 마스터")
}

#[derive(Default)]
struct CountingStatements {
    asked: RwLock<Vec<String>>,
}

const RATE_LIMITED_SYMBOL: &str = "000660";

impl CountingStatements {
    fn asked_for(&self, code: &str) -> usize {
        self.asked
            .read()
            .expect("잠금")
            .iter()
            .filter(|one| one.as_str() == code)
            .count()
    }
}

impl Fundamentals for CountingStatements {
    fn statements(
        &self,
        symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>> + Send
    {
        if let Ok(mut seen) = self.asked.write() {
            seen.push(symbol.as_str().to_owned());
        }
        let answer = if symbol.as_str() == RATE_LIMITED_SYMBOL {
            Err(InformationError::Unavailable(ResetTime::NotProvided))
        } else {
            Ok(DataAvailability::NoData)
        };
        std::future::ready(answer)
    }

    fn share_count(
        &self,
        _symbol: &Symbol,
        _period_end: CalendarDate,
    ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
    {
        std::future::ready(Ok(DataAvailability::NoData))
    }
}

fn directory_with(masters: &[MasterInstrument]) -> InstrumentDirectory {
    let directory = InstrumentDirectory::default();
    directory.replace(masters);
    directory
}

fn targets(
    directory: &InstrumentDirectory,
    picks: &[(&str, QuantPositionRole)],
) -> Vec<(DirectoryEntry, QuantPositionRole)> {
    picks
        .iter()
        .map(|(code, role)| {
            (
                directory
                    .entry(&Symbol::try_new(code).expect("종목"))
                    .expect("항목"),
                *role,
            )
        })
        .collect()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("런타임")
}

fn gather(
    statements: &CountingStatements,
    picked: &[(DirectoryEntry, QuantPositionRole)],
    remembered: &[GatheredTarget],
    mode: GatherMode,
    seconds: i64,
) -> Vec<GatheredTarget> {
    runtime().block_on(gather_comparison(
        statements,
        &Unavailable,
        picked,
        GatherPlan {
            mode,
            remembered,
            now: at(seconds),
        },
    ))
}

#[test]
fn a_held_preferred_share_never_reaches_fundamentals_or_the_scoring_set() {
    let directory = directory_with(&[
        kr_master("005380", "현대차", CommonShare::Common),
        kr_master("005387", "현대차2우B", CommonShare::Other),
    ]);
    let picked = targets(
        &directory,
        &[
            ("005380", QuantPositionRole::Held),
            ("005387", QuantPositionRole::Held),
        ],
    );
    let statements = CountingStatements::default();
    let gathered = gather(&statements, &picked, &[], GatherMode::Fresh, 1_796_000_000);
    assert!(statements.asked_for("005380") > 0_usize);
    assert_eq!(statements.asked_for("005387"), 0_usize);
    let rows = rows_from_gathered(&directory, &picked, &gathered);
    let preferred = rows
        .iter()
        .find(|row| row.symbol == "005387")
        .expect("우선주 행");
    assert_eq!(preferred.data, UiComparisonData::NotCommonShare);
    assert!(preferred.scores.is_none());
    assert!(
        rows.iter().all(|row| row.data != UiComparisonData::Scored),
        "보통주도 재무가 없으면 채점 집합이 비어야 한다"
    );
}

#[test]
fn a_retry_reuses_settled_rows_and_asks_again_only_for_deferred_ones() {
    let directory = directory_with(&[
        kr_master(RATE_LIMITED_SYMBOL, "SK하이닉스", CommonShare::Common),
        kr_master("035420", "NAVER", CommonShare::Common),
    ]);
    let picked = targets(
        &directory,
        &[
            (RATE_LIMITED_SYMBOL, QuantPositionRole::Candidate),
            ("035420", QuantPositionRole::Candidate),
        ],
    );
    let statements = CountingStatements::default();
    let first = gather(&statements, &picked, &[], GatherMode::Fresh, 1_796_000_000);
    let first_rows = rows_from_gathered(&directory, &picked, &first);
    assert_eq!(
        first_rows
            .iter()
            .map(|row| (row.symbol.as_str(), row.data))
            .collect::<Vec<_>>(),
        vec![
            (RATE_LIMITED_SYMBOL, UiComparisonData::Deferred),
            ("035420", UiComparisonData::NoFinancials),
        ]
    );
    let per_round_deferred = statements.asked_for(RATE_LIMITED_SYMBOL);
    let per_round_settled = statements.asked_for("035420");
    assert!(per_round_deferred > 0_usize && per_round_settled > 0_usize);
    let retried = gather(
        &statements,
        &picked,
        &first,
        GatherMode::RetryDeferred,
        1_796_000_060,
    );
    assert_eq!(
        statements.asked_for(RATE_LIMITED_SYMBOL),
        per_round_deferred * 2
    );
    assert_eq!(statements.asked_for("035420"), per_round_settled);
    assert_eq!(retried.len(), picked.len());
    let _fresh_again = gather(
        &statements,
        &picked,
        &retried,
        GatherMode::Fresh,
        1_796_000_120,
    );
    assert_eq!(
        statements.asked_for(RATE_LIMITED_SYMBOL),
        per_round_deferred * 3
    );
    assert_eq!(statements.asked_for("035420"), per_round_settled * 2);
}

#[test]
fn a_retry_after_the_six_hour_window_asks_for_every_row_again() {
    let directory = directory_with(&[kr_master("035420", "NAVER", CommonShare::Common)]);
    let picked = targets(&directory, &[("035420", QuantPositionRole::Candidate)]);
    let statements = CountingStatements::default();
    let first = gather(&statements, &picked, &[], GatherMode::Fresh, 1_796_000_000);
    let per_round = statements.asked_for("035420");
    let _within = gather(
        &statements,
        &picked,
        &first,
        GatherMode::RetryDeferred,
        1_796_021_600,
    );
    assert_eq!(statements.asked_for("035420"), per_round);
    let _expired = gather(
        &statements,
        &picked,
        &first,
        GatherMode::RetryDeferred,
        1_796_021_601,
    );
    assert_eq!(statements.asked_for("035420"), per_round * 2);
}

#[test]
fn a_remembered_row_for_another_role_is_not_reused() {
    let directory = directory_with(&[kr_master("035420", "NAVER", CommonShare::Common)]);
    let as_candidate = targets(&directory, &[("035420", QuantPositionRole::Candidate)]);
    let as_held = targets(&directory, &[("035420", QuantPositionRole::Held)]);
    let statements = CountingStatements::default();
    let first = gather(
        &statements,
        &as_candidate,
        &[],
        GatherMode::Fresh,
        1_796_000_000,
    );
    let per_round = statements.asked_for("035420");
    let _held = gather(
        &statements,
        &as_held,
        &first,
        GatherMode::RetryDeferred,
        1_796_000_060,
    );
    assert_eq!(statements.asked_for("035420"), per_round * 2);
}
