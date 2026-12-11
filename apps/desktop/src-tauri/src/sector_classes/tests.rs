use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use application::{AccessDenial, Clock, HttpStatus, PortError, PortErrorKind, ReadEndpoint};
use domain::{
    AllocationInstrument, CommonShare, Currency, DisplayInstrumentName, InstrumentClassification,
    InstrumentId, KnownMarket, KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode,
    MasterInstrument, MasterInstrumentRow, MasterSecurityType, Nanosecond, NumericInput,
    NxtTrading, OffsetSeconds, SectorCatalog, SectorComposition, SectorDepth, SectorId,
    SectorMetadataRow, SectorStockRow, Symbol, Timestamp, TradingSuspension, UnixSeconds,
};

use super::{SectorClasses, SectorFeed};
use crate::ipc::state::BoxFuture;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

struct Fixed;
impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        at(1_790_000_000)
    }
}

fn master(symbol: &str, kind: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new(symbol).expect("심볼"),
        instrument_id: InstrumentId::try_new(&format!("inst-{symbol}")).expect("ID"),
        name: DisplayInstrumentName::try_new("종목").expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new(kind).expect("유형")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: at(1_790_000_000),
    })
    .expect("마스터")
}

fn sector() -> SectorId {
    SectorId::try_new("semiconductor").expect("섹터")
}

enum Catalog {
    Answers,
    Fails,
}

struct Feed {
    catalog: Catalog,
    calls: AtomicUsize,
}

impl Feed {
    fn new(catalog: Catalog) -> Self {
        Self {
            catalog,
            calls: AtomicUsize::new(0),
        }
    }
}

fn denied(endpoint: ReadEndpoint) -> PortError {
    PortError::new(
        endpoint,
        HttpStatus::NotReceived,
        PortErrorKind::AccessDenied(AccessDenial::InvalidCredentials),
    )
}

impl SectorFeed for Feed {
    fn catalog(&self) -> BoxFuture<'_, Result<SectorCatalog, PortError>> {
        let _seen = self.calls.fetch_add(1, Ordering::SeqCst);
        let reply = match self.catalog {
            Catalog::Answers => Ok(SectorCatalog::from_response(
                vec![SectorMetadataRow {
                    id: sector(),
                    name: DisplayInstrumentName::try_new("반도체").expect("이름"),
                    depth: SectorDepth::Major,
                    parent: None,
                }],
                at(1_790_000_000),
            )
            .expect("목록")),
            Catalog::Fails => Err(denied(ReadEndpoint::Sectors)),
        };
        Box::pin(std::future::ready(reply))
    }

    fn composition<'a>(
        &'a self,
        sector: &'a SectorId,
        market: KnownMarket,
    ) -> BoxFuture<'a, Result<SectorComposition, PortError>> {
        let reply = SectorComposition::from_stocks_response(
            sector.clone(),
            market,
            vec![SectorStockRow {
                symbol: Symbol::try_new("005930").expect("심볼"),
                currency: Currency::Krw,
                market_capitalization: Some(NumericInput::try_new("1000").expect("시총")),
                trading_amount: None,
            }],
            at(1_790_000_000),
        )
        .map_err(|_error| denied(ReadEndpoint::SectorComposition));
        Box::pin(std::future::ready(reply))
    }
}

fn shared(feed: &Arc<Feed>) -> Arc<dyn SectorFeed> {
    Arc::<Feed>::clone(feed)
}

fn classification(
    classes: &SectorClasses,
    masters: &[MasterInstrument],
) -> Vec<(Symbol, InstrumentClassification)> {
    let assignments = tauri::async_runtime::block_on(classes.assignments(masters)).expect("분류");
    assignments
        .entries()
        .map(|(instrument, class): (&AllocationInstrument, _)| {
            (instrument.symbol().clone(), class.clone())
        })
        .collect()
}

#[test]
fn held_stocks_get_their_major_sector_and_etfs_are_funds() {
    let feed = Arc::new(Feed::new(Catalog::Answers));
    let classes = SectorClasses::new(shared(&feed), Arc::new(Fixed));
    let masters = [master("005930", "STOCK"), master("069500", "ETF")];
    assert_eq!(
        classification(&classes, &masters),
        vec![
            (
                Symbol::try_new("005930").expect("심볼"),
                InstrumentClassification::Sector(sector())
            ),
            (
                Symbol::try_new("069500").expect("심볼"),
                InstrumentClassification::EtfFund
            ),
        ]
    );
    let _again = classification(&classes, &masters);
    assert_eq!(
        feed.calls.load(Ordering::SeqCst),
        1,
        "하루 안에는 다시 받지 않는다"
    );
}

#[test]
fn a_failed_sector_list_still_marks_etfs_and_retries_later() {
    let feed = Arc::new(Feed::new(Catalog::Fails));
    let classes = SectorClasses::new(shared(&feed), Arc::new(Fixed));
    let masters = [master("005930", "STOCK"), master("069500", "ETF")];
    assert_eq!(
        classification(&classes, &masters),
        vec![
            (
                Symbol::try_new("005930").expect("심볼"),
                InstrumentClassification::Unclassified
            ),
            (
                Symbol::try_new("069500").expect("심볼"),
                InstrumentClassification::EtfFund
            ),
        ]
    );
    let _again = classification(&classes, &masters);
    assert_eq!(
        feed.calls.load(Ordering::SeqCst),
        4,
        "실패는 저장하지 않고 다시 시도한다"
    );
}

struct PausedFeed {
    gate: tokio::sync::Semaphore,
    inner: Feed,
}

impl SectorFeed for PausedFeed {
    fn catalog(&self) -> BoxFuture<'_, Result<SectorCatalog, PortError>> {
        Box::pin(async {
            self.gate
                .acquire()
                .await
                .expect("catalog released")
                .forget();
            self.inner.catalog().await
        })
    }

    fn composition<'a>(
        &'a self,
        sector: &'a SectorId,
        market: KnownMarket,
    ) -> BoxFuture<'a, Result<SectorComposition, PortError>> {
        self.inner.composition(sector, market)
    }
}

#[test]
fn dashboard_reads_fund_and_unknown_while_the_shared_catalog_is_pending() {
    use super::{HoldingSectors, SectorRefresh};
    let feed = Arc::new(PausedFeed {
        gate: tokio::sync::Semaphore::new(0),
        inner: Feed::new(Catalog::Answers),
    });
    let classes = SectorClasses::new(Arc::<PausedFeed>::clone(&feed), Arc::new(Fixed));
    let masters = [master("005930", "STOCK"), master("069500", "ETF")];
    let stock = AllocationInstrument::new(&masters[0].order_instrument().expect("종목"));
    let fund = AllocationInstrument::new(&masters[1].order_instrument().expect("펀드"));
    let read = || HoldingSectors::read(&masters, Some(&classes), at(1_790_000_000)).expect("분류");
    for _ in 0_u8..2_u8 {
        let pending = read();
        assert_eq!(pending.refresh, SectorRefresh::Pending);
        assert_eq!(
            pending.assignments.classification(&stock),
            Some(&InstrumentClassification::Unclassified)
        );
        assert_eq!(
            pending.assignments.classification(&fund),
            Some(&InstrumentClassification::EtfFund)
        );
    }
    feed.gate.add_permits(1);
    let _ready = tauri::async_runtime::block_on(classes.assignments(&masters)).expect("분류");
    let done = read();
    assert_eq!(done.refresh, SectorRefresh::Settled);
    assert_eq!(
        done.names.get(&sector()).expect("업종명").as_str(),
        "반도체"
    );
    assert_eq!(
        done.assignments.classification(&stock),
        Some(&InstrumentClassification::Sector(sector()))
    );
    assert_eq!(feed.inner.calls.load(Ordering::SeqCst), 1);
}

struct MovableClock(std::sync::atomic::AtomicI64);

impl Clock for MovableClock {
    fn now(&self) -> Timestamp {
        at(self.0.load(Ordering::SeqCst))
    }
}

struct PartialFeed {
    inner: Feed,
    compositions: AtomicUsize,
}

impl SectorFeed for PartialFeed {
    fn catalog(&self) -> BoxFuture<'_, Result<SectorCatalog, PortError>> {
        self.inner.catalog()
    }

    fn composition<'a>(
        &'a self,
        _sector: &'a SectorId,
        _market: KnownMarket,
    ) -> BoxFuture<'a, Result<SectorComposition, PortError>> {
        let _seen = self.compositions.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(Err(denied(
            ReadEndpoint::SectorComposition,
        ))))
    }
}

#[test]
fn a_partial_catalog_is_reused_for_fifteen_minutes_before_refetching_every_sector() {
    let start = 1_790_000_000;
    let feed = Arc::new(PartialFeed {
        inner: Feed::new(Catalog::Answers),
        compositions: AtomicUsize::new(0),
    });
    let clock = Arc::new(MovableClock(std::sync::atomic::AtomicI64::new(start)));
    let classes = SectorClasses::new(
        Arc::<PartialFeed>::clone(&feed),
        Arc::<MovableClock>::clone(&clock),
    );
    let masters = [master("005930", "STOCK")];
    let _first = classification(&classes, &masters);
    assert_eq!(feed.inner.calls.load(Ordering::SeqCst), 1);
    assert_eq!(feed.compositions.load(Ordering::SeqCst), 1);

    for minute in 1..15 {
        clock.0.store(start + minute * 60, Ordering::SeqCst);
        let _again = classification(&classes, &masters);
    }
    assert_eq!(feed.inner.calls.load(Ordering::SeqCst), 1);
    assert_eq!(feed.compositions.load(Ordering::SeqCst), 1);

    clock.0.store(start + 900, Ordering::SeqCst);
    let _refreshed = classification(&classes, &masters);
    assert_eq!(feed.inner.calls.load(Ordering::SeqCst), 2);
    assert_eq!(feed.compositions.load(Ordering::SeqCst), 2);
}

struct OutageFeed {
    catalog: Result<(), application::UnavailableCause>,
    member: application::UnavailableCause,
    catalogs: AtomicUsize,
    members: AtomicUsize,
}

fn outage(cause: application::UnavailableCause) -> PortError {
    PortError::new(
        ReadEndpoint::Sectors,
        HttpStatus::NotReceived,
        PortErrorKind::Unavailable {
            cause,
            retry: application::RetryDelay::Unknown,
        },
    )
}

impl SectorFeed for OutageFeed {
    fn catalog(&self) -> BoxFuture<'_, Result<SectorCatalog, PortError>> {
        let _seen = self.catalogs.fetch_add(1, Ordering::SeqCst);
        let reply = match self.catalog {
            Ok(()) => Ok(SectorCatalog::from_response(
                ["semiconductor", "battery", "bank"]
                    .into_iter()
                    .map(|name| SectorMetadataRow {
                        id: SectorId::try_new(name).expect("섹터"),
                        name: DisplayInstrumentName::try_new(name).expect("이름"),
                        depth: SectorDepth::Major,
                        parent: None,
                    })
                    .collect(),
                at(1_790_000_000),
            )
            .expect("목록")),
            Err(cause) => Err(outage(cause)),
        };
        Box::pin(std::future::ready(reply))
    }

    fn composition<'a>(
        &'a self,
        _sector: &'a SectorId,
        _market: KnownMarket,
    ) -> BoxFuture<'a, Result<SectorComposition, PortError>> {
        let _seen = self.members.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(Err(outage(self.member))))
    }
}

fn outage_feed(
    catalog: Result<(), application::UnavailableCause>,
    member: application::UnavailableCause,
) -> Arc<OutageFeed> {
    Arc::new(OutageFeed {
        catalog,
        member,
        catalogs: AtomicUsize::new(0),
        members: AtomicUsize::new(0),
    })
}

#[test]
fn an_unreachable_sector_list_waits_a_minute_before_the_snapshot_path_asks_again() {
    let start = 1_790_000_000;
    let feed = outage_feed(
        Err(application::UnavailableCause::Network),
        application::UnavailableCause::Network,
    );
    let clock = Arc::new(MovableClock(std::sync::atomic::AtomicI64::new(start)));
    let classes = SectorClasses::new(
        Arc::<OutageFeed>::clone(&feed),
        Arc::<MovableClock>::clone(&clock),
    );
    let masters = [master("005930", "STOCK"), master("000660", "STOCK")];
    let _first = classification(&classes, &masters);
    let _names = tauri::async_runtime::block_on(classes.sector_names());
    assert_eq!(feed.catalogs.load(Ordering::SeqCst), 2);
    clock.0.store(start + 59, Ordering::SeqCst);
    let _again = classification(&classes, &masters);
    let _names_again = tauri::async_runtime::block_on(classes.sector_names());
    assert_eq!(feed.catalogs.load(Ordering::SeqCst), 2);
    clock.0.store(start + 60, Ordering::SeqCst);
    let _later = classification(&classes, &masters);
    assert_eq!(feed.catalogs.load(Ordering::SeqCst), 3);
}

#[test]
fn network_or_rate_limit_failures_on_two_sectors_in_a_row_stop_reading_the_remaining_members() {
    for (cause, expected) in [
        (application::UnavailableCause::Network, 2),
        (application::UnavailableCause::RateLimited, 2),
        (application::UnavailableCause::ServerError, 3),
    ] {
        let feed = outage_feed(Ok(()), cause);
        let classes = SectorClasses::new(Arc::<OutageFeed>::clone(&feed), Arc::new(Fixed));
        let _first = classification(&classes, &[master("005930", "STOCK")]);
        assert_eq!(feed.members.load(Ordering::SeqCst), expected, "{cause:?}");
    }
}

struct UnevenFeed {
    failing: application::UnavailableCause,
    broken: std::sync::RwLock<Vec<SectorId>>,
    catalog_down: std::sync::RwLock<Option<application::UnavailableCause>>,
    catalogs: AtomicUsize,
    members: AtomicUsize,
    broken_reads: AtomicUsize,
}

impl SectorFeed for UnevenFeed {
    fn catalog(&self) -> BoxFuture<'_, Result<SectorCatalog, PortError>> {
        let _seen = self.catalogs.fetch_add(1, Ordering::SeqCst);
        let down = *self.catalog_down.read().expect("목록 상태");
        if let Some(cause) = down {
            return Box::pin(std::future::ready(Err(outage(cause))));
        }
        Box::pin(std::future::ready(Ok(SectorCatalog::from_response(
            ["semiconductor", "battery", "bank"]
                .into_iter()
                .map(|name| SectorMetadataRow {
                    id: SectorId::try_new(name).expect("섹터"),
                    name: DisplayInstrumentName::try_new(name).expect("이름"),
                    depth: SectorDepth::Major,
                    parent: None,
                })
                .collect(),
            at(1_790_000_000),
        )
        .expect("목록"))))
    }

    fn composition<'a>(
        &'a self,
        sector: &'a SectorId,
        market: KnownMarket,
    ) -> BoxFuture<'a, Result<SectorComposition, PortError>> {
        let _seen = self.members.fetch_add(1, Ordering::SeqCst);
        if self.broken.read().expect("고장 목록").contains(sector) {
            let _broken = self.broken_reads.fetch_add(1, Ordering::SeqCst);
            return Box::pin(std::future::ready(Err(outage(self.failing))));
        }
        let symbol = if sector.as_str() == "semiconductor" {
            "005930"
        } else {
            "373220"
        };
        Box::pin(std::future::ready(
            SectorComposition::from_stocks_response(
                sector.clone(),
                market,
                vec![SectorStockRow {
                    symbol: Symbol::try_new(symbol).expect("심볼"),
                    currency: Currency::Krw,
                    market_capitalization: Some(NumericInput::try_new("1000").expect("시총")),
                    trading_amount: None,
                }],
                at(1_790_000_000),
            )
            .map_err(|_error| denied(ReadEndpoint::SectorComposition)),
        ))
    }
}

fn uneven(failing: application::UnavailableCause, broken: &[&str]) -> Arc<UnevenFeed> {
    Arc::new(UnevenFeed {
        failing,
        broken: std::sync::RwLock::new(
            broken
                .iter()
                .map(|name| SectorId::try_new(name).expect("섹터"))
                .collect(),
        ),
        catalog_down: std::sync::RwLock::new(None),
        catalogs: AtomicUsize::new(0),
        members: AtomicUsize::new(0),
        broken_reads: AtomicUsize::new(0),
    })
}

fn moving(start: i64) -> Arc<MovableClock> {
    Arc::new(MovableClock(std::sync::atomic::AtomicI64::new(start)))
}

#[test]
fn a_partial_refresh_reads_again_only_the_members_that_were_missing() {
    let start = 1_790_000_000;
    let feed = uneven(application::UnavailableCause::ServerError, &["bank"]);
    let clock = moving(start);
    let classes = SectorClasses::new(
        Arc::<UnevenFeed>::clone(&feed),
        Arc::<MovableClock>::clone(&clock),
    );
    let masters = [master("005930", "STOCK")];
    let semiconductor = vec![(
        Symbol::try_new("005930").expect("심볼"),
        InstrumentClassification::Sector(sector()),
    )];
    assert_eq!(classification(&classes, &masters), semiconductor);
    assert_eq!(feed.members.load(Ordering::SeqCst), 3);

    for (offset, members, broken) in [(899, 3, 1), (900, 4, 2), (1_799, 4, 2), (1_800, 5, 3)] {
        clock.0.store(start + offset, Ordering::SeqCst);
        assert_eq!(
            classification(&classes, &masters),
            semiconductor,
            "{offset}"
        );
        assert_eq!(feed.members.load(Ordering::SeqCst), members, "{offset}");
        assert_eq!(feed.broken_reads.load(Ordering::SeqCst), broken, "{offset}");
    }
    assert_eq!(feed.catalogs.load(Ordering::SeqCst), 3);
}

#[test]
fn members_kept_across_partial_refreshes_are_read_again_a_day_after_the_first_read() {
    let start = 1_790_000_000;
    let feed = uneven(application::UnavailableCause::ServerError, &["bank"]);
    let clock = moving(start);
    let classes = SectorClasses::new(
        Arc::<UnevenFeed>::clone(&feed),
        Arc::<MovableClock>::clone(&clock),
    );
    let masters = [master("005930", "STOCK")];
    let _first = classification(&classes, &masters);
    clock.0.store(start + 86_000, Ordering::SeqCst);
    let _partial = classification(&classes, &masters);
    assert_eq!(feed.members.load(Ordering::SeqCst), 4);
    clock.0.store(start + 86_400, Ordering::SeqCst);
    let _day = classification(&classes, &masters);
    assert_eq!(feed.members.load(Ordering::SeqCst), 7);
}

#[test]
fn one_sector_failing_on_the_network_does_not_hold_back_the_ones_after_it() {
    for cause in [
        application::UnavailableCause::Network,
        application::UnavailableCause::RateLimited,
    ] {
        let start = 1_790_000_000;
        let feed = uneven(cause, &["battery"]);
        let clock = moving(start);
        let classes = SectorClasses::new(
            Arc::<UnevenFeed>::clone(&feed),
            Arc::<MovableClock>::clone(&clock),
        );
        let masters = [master("005930", "STOCK")];
        let _first = classification(&classes, &masters);
        assert_eq!(feed.members.load(Ordering::SeqCst), 3, "{cause:?}");
        clock.0.store(start + 900, Ordering::SeqCst);
        let _second = classification(&classes, &masters);
        assert_eq!(feed.members.load(Ordering::SeqCst), 4, "{cause:?}");
        assert_eq!(feed.broken_reads.load(Ordering::SeqCst), 2, "{cause:?}");
    }
}

#[test]
fn a_read_halted_by_two_outages_in_a_row_keeps_what_it_read_and_resumes_at_the_skipped_member() {
    let start = 1_790_000_000;
    let feed = uneven(
        application::UnavailableCause::Network,
        &["semiconductor", "battery"],
    );
    let clock = moving(start);
    let classes = SectorClasses::new(
        Arc::<UnevenFeed>::clone(&feed),
        Arc::<MovableClock>::clone(&clock),
    );
    let masters = [master("005930", "STOCK")];
    let _first = classification(&classes, &masters);
    assert_eq!(feed.members.load(Ordering::SeqCst), 2);
    feed.broken.write().expect("고장 목록").clear();
    clock.0.store(start + 900, Ordering::SeqCst);
    let semiconductor = vec![(
        Symbol::try_new("005930").expect("심볼"),
        InstrumentClassification::Sector(sector()),
    )];
    assert_eq!(classification(&classes, &masters), semiconductor);
    assert_eq!(feed.members.load(Ordering::SeqCst), 5);
    assert_eq!(feed.broken_reads.load(Ordering::SeqCst), 2);
}

#[test]
fn a_sector_list_failure_while_refreshing_a_partial_result_keeps_serving_it() {
    let start = 1_790_000_000;
    let feed = uneven(application::UnavailableCause::ServerError, &["bank"]);
    let clock = moving(start);
    let classes = SectorClasses::new(
        Arc::<UnevenFeed>::clone(&feed),
        Arc::<MovableClock>::clone(&clock),
    );
    let masters = [master("005930", "STOCK")];
    let semiconductor = vec![(
        Symbol::try_new("005930").expect("심볼"),
        InstrumentClassification::Sector(sector()),
    )];
    assert_eq!(classification(&classes, &masters), semiconductor);
    assert_eq!(feed.members.load(Ordering::SeqCst), 3);
    *feed.catalog_down.write().expect("목록 상태") = Some(application::UnavailableCause::Network);

    for (offset, catalogs) in [(900, 2), (930, 2), (959, 2)] {
        clock.0.store(start + offset, Ordering::SeqCst);
        let served =
            tauri::async_runtime::block_on(classes.snapshot(KnownMarket::Kr, at(start + offset)))
                .expect("이전 결과");
        assert_eq!(served.compositions().len(), 2, "{offset}");
        assert_eq!(
            classification(&classes, &masters),
            semiconductor,
            "{offset}"
        );
        let polled = super::HoldingSectors::read(&masters, Some(&classes), at(start + offset))
            .expect("대시보드");
        assert_eq!(polled.refresh, super::SectorRefresh::Settled, "{offset}");
        assert_eq!(polled.names.len(), 1, "{offset}");
        assert_eq!(feed.catalogs.load(Ordering::SeqCst), catalogs, "{offset}");
        assert_eq!(feed.members.load(Ordering::SeqCst), 3, "{offset}");
    }

    *feed.catalog_down.write().expect("목록 상태") = None;
    clock.0.store(start + 960, Ordering::SeqCst);
    let refreshed =
        tauri::async_runtime::block_on(classes.snapshot(KnownMarket::Kr, at(start + 960)))
            .expect("다시 읽은 결과");
    assert_eq!(refreshed.compositions().len(), 2);
    assert_eq!(feed.catalogs.load(Ordering::SeqCst), 3);
    assert_eq!(feed.members.load(Ordering::SeqCst), 4);
    assert_eq!(feed.broken_reads.load(Ordering::SeqCst), 2);
}

#[test]
fn dashboard_polling_for_half_an_hour_with_one_failing_sector_does_not_reread_every_minute() {
    use super::HoldingSectors;
    let start = 1_790_000_000;
    let feed = uneven(application::UnavailableCause::ServerError, &["bank"]);
    let clock = moving(start);
    let classes = SectorClasses::new(
        Arc::<UnevenFeed>::clone(&feed),
        Arc::<MovableClock>::clone(&clock),
    );
    let masters = [master("005930", "STOCK")];
    for poll in 0..900 {
        let second = poll * 2;
        clock.0.store(start + second, Ordering::SeqCst);
        let _polled = HoldingSectors::read(&masters, Some(&classes), at(start + second));
        let _settled =
            tauri::async_runtime::block_on(classes.snapshot(KnownMarket::Kr, at(start + second)));
    }
    assert_eq!(feed.catalogs.load(Ordering::SeqCst), 2);
    assert_eq!(feed.members.load(Ordering::SeqCst), 4);
    assert_eq!(feed.broken_reads.load(Ordering::SeqCst), 2);
}

#[test]
fn a_daily_full_read_halted_by_outages_keeps_the_last_members_and_rereads_only_those_later() {
    let start = 1_790_000_000;
    let feed = uneven(application::UnavailableCause::Network, &[]);
    let clock = moving(start);
    let classes = SectorClasses::new(
        Arc::<UnevenFeed>::clone(&feed),
        Arc::<MovableClock>::clone(&clock),
    );
    let masters = [master("005930", "STOCK"), master("373220", "STOCK")];
    let before = classification(&classes, &masters);
    assert!(
        before
            .iter()
            .all(|(_symbol, class)| *class != InstrumentClassification::Unclassified),
        "{before:?}"
    );
    assert_eq!(feed.members.load(Ordering::SeqCst), 3);

    *feed.broken.write().expect("고장 목록") = vec![
        SectorId::try_new("battery").expect("섹터"),
        SectorId::try_new("bank").expect("섹터"),
    ];
    clock.0.store(start + 86_400, Ordering::SeqCst);
    assert_eq!(classification(&classes, &masters), before);
    assert_eq!(feed.members.load(Ordering::SeqCst), 6);
    assert_eq!(feed.broken_reads.load(Ordering::SeqCst), 2);
    let polled = super::HoldingSectors::read(&masters, Some(&classes), at(start + 86_400))
        .expect("대시보드");
    assert_eq!(polled.names.len(), 2);

    feed.broken.write().expect("고장 목록").clear();
    clock.0.store(start + 86_400 + 899, Ordering::SeqCst);
    assert_eq!(classification(&classes, &masters), before);
    assert_eq!(feed.members.load(Ordering::SeqCst), 6);
    clock.0.store(start + 86_400 + 900, Ordering::SeqCst);
    assert_eq!(classification(&classes, &masters), before);
    assert_eq!(feed.members.load(Ordering::SeqCst), 8);
    assert_eq!(feed.catalogs.load(Ordering::SeqCst), 3);
}
