use super::{Cautions, Desk, Naming, Standing, first_grounded, headlines, pool};
use crate::{
    collected_links::TitleLinker, holdings_link::InstrumentDirectory, news_tracking::MatchName,
};
use application::{
    CandidateNewsRepository, CandleToolLine, CandleWindow, CandlesToolView, CollectedEntry,
    CollectedItemHandle, CollectedObservation, DashboardSubject, DataAvailability, FeedCursor,
    InformationError, ObservedCollectedItem, PublicationTime, StockAlias, SystemFailure,
    SystemPort, SystemPortError, TrackedInstrument,
};
use domain::{
    Currency, DisplayInstrumentName, InstrumentId, KnownMarket, Money, Nanosecond, NewsItem,
    NewsSource, NormalizedUrl, NumericInput, OffsetSeconds, Symbol, Timestamp, UnixSeconds,
    UntrustedText,
};
use sources::TargetedHeadlines;
use testkit_ports::{
    SteppedClock,
    tool_read_fakes::{FixedMarketToolReads, MarketReadCall},
};

const NOW: i64 = 1_800_000_000;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}
fn symbol(raw: &str) -> Symbol {
    Symbol::try_new(raw).expect("종목코드")
}
fn entrant(ticker: &str, route: pool::Route) -> pool::Entrant {
    pool::Entrant {
        target: TrackedInstrument {
            symbol: symbol(ticker),
            name: DisplayInstrumentName::try_new(ticker).expect("종목명"),
            market: KnownMarket::Us,
            aliases: Vec::new(),
        },
        routes: vec![route],
    }
}
fn observed(entry: CollectedEntry, ticker: &str) -> ObservedCollectedItem {
    ObservedCollectedItem {
        handle: CollectedItemHandle::try_new("handle").expect("핸들"),
        entry,
        published_at: PublicationTime::Known(at(NOW - 3_600)),
        collected_at: at(NOW - 60),
        instruments: vec![InstrumentId::try_new(ticker).expect("식별자")],
    }
}
fn article(ticker: &str, title: &str) -> ObservedCollectedItem {
    observed(
        CollectedEntry::News(NewsItem::new(
            NewsSource::Yonhap,
            NormalizedUrl::try_new(&format!("https://www.yna.co.kr/view/{ticker}")).expect("주소"),
            UntrustedText::try_new(title).expect("제목"),
            None,
        )),
        ticker,
    )
}
fn filing(ticker: &str, receipt: &str, title: &str) -> ObservedCollectedItem {
    observed(
        CollectedEntry::Disclosure(domain::Disclosure::new(
            domain::ReceiptNo::Dart(domain::DartReceiptNo::try_new(receipt).expect("접수")),
            NormalizedUrl::try_new(&format!(
                "https://dart.fss.or.kr/dsaf001/main.do?rcpNo={receipt}"
            ))
            .expect("주소"),
            UntrustedText::try_new(title).expect("제목"),
            None,
        )),
        ticker,
    )
}
fn archive(items: Vec<ObservedCollectedItem>) -> headlines::Archive {
    headlines::Archive {
        items,
        settings: None,
        failed: false,
    }
}
fn bars(ticker: &str) -> CandlesToolView {
    let price =
        Money::parse(&NumericInput::try_new("112").expect("금액"), Currency::Usd).expect("달러");
    CandlesToolView {
        symbol: symbol(ticker),
        market: KnownMarket::Us,
        collected_at: at(NOW),
        lines: vec![CandleToolLine {
            opened_at: at(NOW - 60),
            open: price,
            high: price,
            low: price,
            close: price,
            volume: None,
        }],
    }
}

struct ByTicker;
impl TitleLinker for ByTicker {
    fn instruments_in(&self, _title: &UntrustedText, _aliases: &[StockAlias]) -> Vec<InstrumentId> {
        Vec::new()
    }
    fn instruments_named(&self, title: &UntrustedText, _names: &[MatchName]) -> Vec<InstrumentId> {
        title
            .as_untrusted_str()
            .split(' ')
            .filter_map(|word| InstrumentId::try_new(word).ok())
            .collect()
    }
}
struct NoStore;
impl CandidateNewsRepository for NoStore {
    fn retain_candidate_news(
        &self,
        _item: &NewsItem,
        _instrument: &InstrumentId,
        _published_at: Timestamp,
        _collected_at: Timestamp,
    ) -> impl Future<Output = Result<ObservedCollectedItem, SystemPortError>> + Send {
        std::future::ready(Err(SystemPortError::new(
            SystemPort::Repository,
            SystemFailure::InvalidData,
        )))
    }
}
struct NoFeed;
type Reply =
    Option<Result<DataAvailability<(Vec<CollectedObservation>, FeedCursor)>, InformationError>>;
impl TargetedHeadlines for NoFeed {
    fn target_headlines(
        &self,
        _source: NewsSource,
        _target: &TrackedInstrument,
    ) -> impl Future<Output = Reply> + Send {
        std::future::ready(None)
    }
}

struct Flagged(&'static [&'static str]);
impl Cautions for Flagged {
    fn standing(&self, target: &TrackedInstrument) -> impl Future<Output = Standing> + Send {
        std::future::ready(if self.0.contains(&target.symbol.as_str()) {
            Standing::Flagged
        } else {
            Standing::Clear
        })
    }
}

fn passed(
    entrants: Vec<pool::Entrant>,
    records: &headlines::Archive,
    market: &FixedMarketToolReads,
) -> Option<super::Gathered> {
    watched(entrants, records, market, &Flagged(&[]))
}

fn watched(
    entrants: Vec<pool::Entrant>,
    records: &headlines::Archive,
    market: &FixedMarketToolReads,
    cautions: &Flagged,
) -> Option<super::Gathered> {
    let clock = SteppedClock::new(at(NOW));
    let directory = InstrumentDirectory::default();
    let desk = Desk {
        market,
        cautions,
        records,
        database: None::<&NoStore>,
        reader: None::<&NoFeed>,
        clock: &clock,
    };
    let naming = Naming {
        directory: &directory,
        linker: Some(&ByTicker),
    };
    tauri::async_runtime::block_on(first_grounded(entrants, &desk, &naming))
}

#[test]
fn an_entrant_with_only_prices_is_passed_over_unread_and_the_next_grounded_one_is_taken() {
    let records = archive(vec![article("BBB", "BBB 신규 설비 가동")]);
    let market = FixedMarketToolReads::default().with_candles(Ok(Some(bars("BBB"))));
    let gathered = passed(
        vec![
            entrant("AAA", pool::Route::TradingAmount),
            entrant("BBB", pool::Route::News),
            entrant("CCC", pool::Route::Gainers),
        ],
        &records,
        &market,
    )
    .expect("근거가 있는 후보");
    assert_eq!(
        gathered.subject,
        DashboardSubject::Candidate(
            symbol("BBB"),
            DisplayInstrumentName::try_new("BBB").expect("종목명")
        )
    );
    assert_eq!(gathered.routes, vec![pool::Route::News]);
    let titles = gathered
        .evidence
        .iter()
        .map(|source| source.title.as_untrusted_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(titles.len(), 2);
    assert!(titles.first().expect("시세").starts_with("시세 · "));
    assert!(titles.get(1).expect("기사").starts_with("기사 · "));
    assert_eq!(
        market.calls(),
        vec![MarketReadCall::Candles(
            symbol("BBB"),
            KnownMarket::Us,
            CandleWindow::try_new(5).expect("기간")
        )]
    );
}

#[test]
fn no_grounded_entrant_is_no_candidate_and_reads_no_prices() {
    let records = archive(vec![article("ZZZ", "ZZZ 다른 회사 소식")]);
    let market = FixedMarketToolReads::default().with_candles(Ok(Some(bars("AAA"))));
    assert_eq!(
        passed(
            vec![
                entrant("AAA", pool::Route::TradingAmount),
                entrant("BBB", pool::Route::Supply),
            ],
            &records,
            &market,
        ),
        None
    );
    assert_eq!(passed(Vec::new(), &records, &market), None);
    assert_eq!(market.calls(), Vec::new());
}

#[test]
fn an_entrant_with_an_urgent_filing_is_passed_over_even_with_other_evidence() {
    let records = archive(vec![
        article("AAA", "AAA 수주 소식"),
        filing("AAA", "20261125000001", "AAA 관리종목 지정"),
        filing("BBB", "20261125000002", "BBB 단일판매ㆍ공급계약체결"),
    ]);
    let market = FixedMarketToolReads::default().with_candles(Ok(Some(bars("BBB"))));
    let gathered = passed(
        vec![
            entrant("AAA", pool::Route::Disclosure),
            entrant("BBB", pool::Route::Disclosure),
        ],
        &records,
        &market,
    )
    .expect("경고가 없는 후보");
    assert_eq!(
        gathered.subject,
        DashboardSubject::Candidate(
            symbol("BBB"),
            DisplayInstrumentName::try_new("BBB").expect("종목명")
        )
    );
    assert!(
        gathered
            .evidence
            .iter()
            .any(|source| source.title.as_untrusted_str().starts_with("공시 · "))
    );
    for caution in [
        "투자주의종목 지정",
        "투자경고종목 지정예고",
        "투자위험종목 지정",
    ] {
        let flagged = archive(vec![filing(
            "AAA",
            "20261125000003",
            &format!("AAA {caution}"),
        )]);
        assert_eq!(
            passed(
                vec![entrant("AAA", pool::Route::Disclosure)],
                &flagged,
                &market
            ),
            None
        );
    }
}

#[test]
fn an_entrant_the_broker_flags_is_passed_over_before_any_price_is_read() {
    let records = archive(vec![
        article("AAA", "AAA 수주 소식"),
        article("BBB", "BBB 신규 설비 가동"),
    ]);
    let market = FixedMarketToolReads::default().with_candles(Ok(Some(bars("BBB"))));
    let entrants = || {
        vec![
            entrant("AAA", pool::Route::Sector),
            entrant("BBB", pool::Route::Supply),
        ]
    };
    let gathered =
        watched(entrants(), &records, &market, &Flagged(&["AAA"])).expect("표지 없는 후보");
    assert_eq!(gathered.routes, vec![pool::Route::Supply]);
    assert_eq!(
        market.calls(),
        vec![MarketReadCall::Candles(
            symbol("BBB"),
            KnownMarket::Us,
            CandleWindow::try_new(5).expect("기간")
        )]
    );
    assert_eq!(
        watched(entrants(), &records, &market, &Flagged(&["AAA", "BBB"])),
        None
    );
}
