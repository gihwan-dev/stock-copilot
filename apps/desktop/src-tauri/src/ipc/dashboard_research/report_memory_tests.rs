use super::UiComparisonData;
use super::deterministic::{
    ComparisonMemory, ReportKey, RowsRequest, eligible_candidate_pool, rows_with_memory,
    share_class_eligibility,
};
use crate::holdings_link::InstrumentDirectory;
use crate::unavailable::Unavailable;
use application::{
    DataAvailability, FinancialFact, FinancialStatement, Fundamentals, InformationError, ResetTime,
};
use domain::{
    CalendarDate, CommonShare, Currency, DisplayInstrumentName, InstrumentId, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
    MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds, SecurityEligibility, Symbol,
    Timestamp, TradingSuspension, UnixSeconds,
};
use std::sync::RwLock;

const DEFERRED_CODE: &str = "000660";
const SETTLED_CODE: &str = "035420";

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn symbol(code: &str) -> Symbol {
    Symbol::try_new(code).expect("종목")
}

fn kr_master(code: &str, name: &str, common_share: CommonShare) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: symbol(code),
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

fn us_master(code: &str, name: &str, common_share: CommonShare) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("NASDAQ").expect("시장"),
        symbol: symbol(code),
        instrument_id: InstrumentId::try_new(&format!("us-{code}")).expect("식별자"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Usd,
        listing_status: ListingStatus::Active,
        common_share,
        korean_detail: None,
        observed_at: at(1_796_000_000),
    })
    .expect("미국 마스터")
}

#[derive(Default)]
struct CountingStatements {
    asked: RwLock<Vec<String>>,
}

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
        self.asked
            .write()
            .expect("잠금")
            .push(symbol.as_str().to_owned());
        let answer = if symbol.as_str() == DEFERRED_CODE {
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

struct Bench {
    directory: InstrumentDirectory,
    memory: ComparisonMemory,
    statements: CountingStatements,
    runtime: tokio::runtime::Runtime,
}

fn bench() -> Bench {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master(DEFERRED_CODE, "SK하이닉스", CommonShare::Common),
        kr_master(SETTLED_CODE, "NAVER", CommonShare::Common),
        kr_master("005387", "현대차2우B", CommonShare::Other),
    ]);
    Bench {
        directory,
        memory: ComparisonMemory::default(),
        statements: CountingStatements::default(),
        runtime: tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("런타임"),
    }
}

fn key(at_unix: i64) -> ReportKey {
    ReportKey {
        scope: String::from("scope-candidates"),
        at: at_unix,
    }
}

impl Bench {
    fn rows(
        &self,
        held: &[Symbol],
        pool: &[Symbol],
        report: Option<&ReportKey>,
    ) -> Vec<(String, UiComparisonData)> {
        self.runtime
            .block_on(rows_with_memory(
                Some(&self.memory),
                &self.statements,
                &Unavailable,
                &self.directory,
                RowsRequest {
                    held,
                    candidate_pool: pool,
                    now: at(1_796_000_000),
                    report,
                },
            ))
            .into_iter()
            .map(|row| (row.symbol, row.data))
            .collect()
    }

    fn candidates(&self, report: Option<&ReportKey>) {
        let _rows = self.rows(&[], &[symbol(DEFERRED_CODE), symbol(SETTLED_CODE)], report);
    }

    fn seal(&self, report: ReportKey) {
        self.runtime.block_on(self.memory.seal(report));
    }
}

#[test]
fn a_backfill_for_the_sealed_report_reuses_its_settled_rows() {
    let bench = bench();
    bench.candidates(None);
    let settled_once = bench.statements.asked_for(SETTLED_CODE);
    let deferred_once = bench.statements.asked_for(DEFERRED_CODE);
    assert!(settled_once > 0_usize && deferred_once > 0_usize);
    bench.seal(key(100));
    bench.candidates(Some(&key(100)));
    assert_eq!(bench.statements.asked_for(SETTLED_CODE), settled_once);
    assert_eq!(bench.statements.asked_for(DEFERRED_CODE), deferred_once * 2);
}

#[test]
fn an_unsealed_or_differently_sealed_memory_is_not_reused() {
    let bench = bench();
    bench.candidates(None);
    let settled_once = bench.statements.asked_for(SETTLED_CODE);
    bench.candidates(Some(&key(100)));
    assert_eq!(bench.statements.asked_for(SETTLED_CODE), settled_once * 2);
    let other = bench_sealed(100);
    let before = other.statements.asked_for(SETTLED_CODE);
    other.candidates(Some(&key(200)));
    assert_eq!(other.statements.asked_for(SETTLED_CODE), before * 2);
}

fn bench_sealed(report_at: i64) -> Bench {
    let bench = bench();
    bench.candidates(None);
    bench.seal(key(report_at));
    bench
}

#[test]
fn a_second_seal_does_not_rename_memory_already_bound_to_a_report() {
    let bench = bench_sealed(100);
    bench.seal(key(200));
    let settled_once = bench.statements.asked_for(SETTLED_CODE);
    bench.candidates(Some(&key(200)));
    assert_eq!(bench.statements.asked_for(SETTLED_CODE), settled_once * 2);
}

#[test]
fn a_late_backfill_of_an_older_report_does_not_overwrite_the_newer_memory() {
    let bench = bench_sealed(100);
    bench.candidates(None);
    bench.seal(key(200));
    let settled_before_old = bench.statements.asked_for(SETTLED_CODE);
    bench.candidates(Some(&key(100)));
    let settled_after_old = bench.statements.asked_for(SETTLED_CODE);
    assert!(settled_after_old > settled_before_old);
    bench.candidates(Some(&key(200)));
    assert_eq!(bench.statements.asked_for(SETTLED_CODE), settled_after_old);
}

#[test]
fn a_late_backfill_does_not_overwrite_a_fresh_gather_still_waiting_for_its_report() {
    let bench = bench_sealed(100);
    bench.candidates(None);
    bench.candidates(Some(&key(100)));
    bench.seal(key(200));
    let settled_before = bench.statements.asked_for(SETTLED_CODE);
    bench.candidates(Some(&key(200)));
    assert_eq!(bench.statements.asked_for(SETTLED_CODE), settled_before);
}

#[test]
fn after_a_restart_the_first_backfill_remembers_for_the_next_round() {
    let bench = bench();
    bench.candidates(Some(&key(100)));
    let settled_once = bench.statements.asked_for(SETTLED_CODE);
    bench.candidates(Some(&key(100)));
    assert_eq!(bench.statements.asked_for(SETTLED_CODE), settled_once);
}

#[test]
fn a_preferred_candidate_leaves_the_population_while_a_held_one_stays_as_a_reason_row() {
    let bench = bench();
    let candidate_rows = bench.rows(&[], &[symbol("005387"), symbol(SETTLED_CODE)], None);
    assert!(candidate_rows.iter().all(|(code, _)| code != "005387"));
    assert_eq!(bench.statements.asked_for("005387"), 0_usize);
    let held_rows = bench.rows(&[symbol("005387")], &[symbol(SETTLED_CODE)], None);
    assert!(held_rows.contains(&(String::from("005387"), UiComparisonData::NotCommonShare)));
    assert_eq!(bench.statements.asked_for("005387"), 0_usize);
}

#[test]
fn a_us_listing_keeps_the_base_eligibility_whatever_the_share_class_flag_says() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        us_master("BRK.B", "버크셔해서웨이 B", CommonShare::Other),
        kr_master("005387", "현대차2우B", CommonShare::Other),
    ]);
    let us_entry = directory.entry(&symbol("BRK.B")).expect("미국 항목");
    assert_eq!(
        share_class_eligibility(&us_entry),
        SecurityEligibility::CommonOrReit
    );
    assert_eq!(
        eligible_candidate_pool(&directory, &[symbol("BRK.B"), symbol("005387")]),
        vec![symbol("BRK.B")]
    );
}
