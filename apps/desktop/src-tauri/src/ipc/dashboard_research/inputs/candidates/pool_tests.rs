use super::{choice, evidence, pool, published};
use crate::{
    holdings_link::InstrumentDirectory, ipc::state::BoxFuture, mcp_market::ToolMarketSource,
};
use application::{
    BriefingSource, CandidateEvidence, CollectedEntry, CollectedItemHandle, DiscoveryLists,
    HttpStatus, InvestorFlowToolLine, InvestorFlowToolView, ObservedCollectedItem, PortError,
    PortErrorKind, PublicationTime, RankingQuery, ReadEndpoint, RetryDelay, SectorRankingQuery,
    TrackedInstrument, UnavailableCause,
};
use domain::{
    CalendarDate, CommonShare, Currency, DiscoveryInput, DiscoveryQuota, DiscoverySeed,
    DiscoverySource, DisplayInstrumentName, EvidenceKind, FxRate, IndicatorCode, InformationSource,
    InstrumentId, InvestorFlow, InvestorGroupRow, InvestorTradingRankings, KnownMarket,
    KoreanMasterDetail, LiquidationTrading, ListingStatus, MarketCalendar, MarketIndicatorQuote,
    MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType, Money, Nanosecond,
    NetTradingRow, NewsItem, NewsSource, NormalizedUrl, NumericInput, NxtTrading, OffsetSeconds,
    QuoteInstrument, RankingCautionFilter, RankingDuration, RankingKind, RankingLimit,
    RankingOrdinal, RankingResponseInput, RankingRow, SectorRanking, StockRanking, Symbol,
    Timestamp, TradingSuspension, UnixSeconds, UntrustedText, select_discovery_candidates,
};
use std::{
    collections::BTreeSet,
    sync::{Arc, mpsc},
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
fn number(raw: &str) -> NumericInput {
    NumericInput::try_new(raw).expect("숫자")
}
fn krw(raw: &str) -> Money {
    Money::parse(&number(raw), Currency::Krw).expect("원화")
}
fn down(endpoint: ReadEndpoint) -> PortError {
    PortError::new(
        endpoint,
        HttpStatus::NotReceived,
        PortErrorKind::Unavailable {
            cause: UnavailableCause::ServerError,
            retry: RetryDelay::Unknown,
        },
    )
}

struct Listing<'a> {
    code: &'a str,
    security: &'a str,
    share: CommonShare,
    krx: TradingSuspension,
}

fn stock(code: &str) -> Listing<'_> {
    Listing {
        code,
        security: "STOCK",
        share: CommonShare::Common,
        krx: TradingSuspension::Clear,
    }
}

fn master(listing: &Listing<'_>) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: symbol(listing.code),
        instrument_id: InstrumentId::try_new(&format!("inst-{}", listing.code)).expect("식별자"),
        name: DisplayInstrumentName::try_new(&format!("합성 {}", listing.code)).expect("이름"),
        security_type: MasterSecurityType::from_code(
            MasterCode::try_new(listing.security).expect("유형"),
        ),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share: listing.share,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: listing.krx,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: at(NOW),
    })
    .expect("마스터")
}

pub(super) fn directory() -> InstrumentDirectory {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        master(&stock("000001")),
        master(&Listing {
            security: "ETF",
            ..stock("000002")
        }),
        master(&Listing {
            share: CommonShare::Other,
            ..stock("000003")
        }),
        master(&Listing {
            krx: TradingSuspension::Suspended,
            ..stock("000004")
        }),
        master(&stock("000005")),
        master(&stock("000006")),
    ]);
    directory
}

fn ranking(kind: RankingKind, market: KnownMarket, symbols: &[&str]) -> StockRanking {
    let code = match kind {
        RankingKind::TopGainers => "TOP_GAINERS",
        RankingKind::MarketTradingAmount
        | RankingKind::MarketTradingVolume
        | RankingKind::TossTradingAmount
        | RankingKind::TossTradingVolume
        | RankingKind::TopLosers
        | RankingKind::Unknown => "MARKET_TRADING_AMOUNT",
    };
    StockRanking::from_response(RankingResponseInput {
        kind: MasterCode::try_new(code).expect("종류"),
        market,
        duration: MasterCode::try_new("1d").expect("기간"),
        limit: RankingLimit::try_new(30).expect("개수"),
        rows: symbols
            .iter()
            .enumerate()
            .map(|(index, value)| RankingRow {
                rank: RankingOrdinal::new(index.saturating_add(1)),
                symbol: symbol(value),
                currency: Currency::Krw,
                volume: number("10"),
                amount: number(&format!("{}", 1000_usize.saturating_sub(index))),
                change_rate: Some(number("0.05")),
            })
            .collect(),
        ranked_at: None,
        collected: at(NOW),
        caution_filter: RankingCautionFilter::Excluded,
    })
    .expect("순위")
}

fn net(symbols: &[&str]) -> Vec<NetTradingRow> {
    symbols
        .iter()
        .enumerate()
        .map(|(index, value)| NetTradingRow {
            rank: RankingOrdinal::new(index.saturating_add(1)),
            symbol: symbol(value),
            currency: Currency::Krw,
            amount: number("1000"),
        })
        .collect()
}

pub(super) struct Feed {
    pub(super) asked: mpsc::Sender<RankingQuery>,
}

impl ToolMarketSource for Feed {
    fn indicator_quotes(
        &self,
        _codes: Vec<IndicatorCode>,
    ) -> BoxFuture<'_, Result<Vec<MarketIndicatorQuote>, PortError>> {
        Box::pin(async { Err(down(ReadEndpoint::Rankings)) })
    }
    fn usd_krw(&self) -> BoxFuture<'_, Result<FxRate, PortError>> {
        Box::pin(async { Err(down(ReadEndpoint::Rankings)) })
    }
    fn calendar(&self, _market: KnownMarket) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        Box::pin(async { Err(down(ReadEndpoint::Rankings)) })
    }
    fn rankings(&self, query: RankingQuery) -> BoxFuture<'_, Result<StockRanking, PortError>> {
        Box::pin(async move {
            let _sent = self.asked.send(query);
            match query.market() {
                KnownMarket::Kr => Ok(ranking(query.kind(), KnownMarket::Kr, &["000001"])),
                KnownMarket::Us => Err(down(ReadEndpoint::Rankings)),
            }
        })
    }
    fn investor_rankings(
        &self,
        limit: RankingLimit,
    ) -> BoxFuture<'_, Result<InvestorTradingRankings, PortError>> {
        Box::pin(async move {
            let group = |buy: &[&str], sell: &[&str]| InvestorGroupRow {
                ranked_at: None,
                net_buy: net(buy),
                net_sell: net(sell),
            };
            InvestorTradingRankings::from_response(
                group(&["000001", "000005"], &["000009"]),
                group(&["000006"], &[]),
                group(&["000008"], &[]),
                limit,
                at(NOW),
            )
            .map_err(|_error| down(ReadEndpoint::InvestorTradingRankings))
        })
    }
    fn sector_rankings(
        &self,
        _query: SectorRankingQuery,
    ) -> BoxFuture<'_, Result<SectorRanking, PortError>> {
        Box::pin(async { Err(down(ReadEndpoint::SectorRankings)) })
    }
    fn stock_investor_flow(
        &self,
        _instrument: QuoteInstrument,
        _from: CalendarDate,
        _through: CalendarDate,
    ) -> BoxFuture<'_, Result<Vec<InvestorFlow>, PortError>> {
        Box::pin(async { Err(down(ReadEndpoint::StockInvestorFlow)) })
    }
}

#[test]
fn rankings_survive_one_market_outage_and_always_ask_without_caution_stocks() {
    let (sender, queries) = mpsc::channel();
    let lists = pool::Lists {
        source: Some(Arc::new(Feed { asked: sender })),
        sectors: None,
    };
    tauri::async_runtime::block_on(async {
        let found = lists.rankings().await.expect("한국 순위");
        assert_eq!(
            found
                .iter()
                .map(|list| (list.kind(), list.market()))
                .collect::<Vec<_>>(),
            vec![
                (RankingKind::MarketTradingAmount, KnownMarket::Kr),
                (RankingKind::TopGainers, KnownMarket::Kr),
            ]
        );
        assert_eq!(
            lists.supply_leaders().await.expect("수급"),
            vec![symbol("000001"), symbol("000005"), symbol("000006")]
        );
        assert_eq!(
            lists.sectors().await,
            Err(PortError::new(
                ReadEndpoint::SectorComposition,
                HttpStatus::NotReceived,
                PortErrorKind::Unavailable {
                    cause: UnavailableCause::Network,
                    retry: RetryDelay::Unknown,
                },
            ))
        );
        assert_eq!(lists.cap_references().await, Vec::new());
    });
    let asked = queries.try_iter().collect::<Vec<_>>();
    assert_eq!(asked.len(), 4);
    for query in asked {
        assert_eq!(query.caution_filter(), RankingCautionFilter::Excluded);
        assert_eq!(query.duration(), RankingDuration::Day);
        assert_eq!(*query.limit().as_usize(), 30);
    }
}

#[test]
fn an_unconnected_broker_offers_no_list() {
    let lists = pool::Lists {
        source: None,
        sectors: None,
    };
    tauri::async_runtime::block_on(async {
        lists.rankings().await.expect_err("순위 없음");
        lists.sectors().await.expect_err("업종 구성 없음");
        lists.supply_leaders().await.expect_err("수급 없음");
    });
}

#[test]
fn held_shown_and_ineligible_listings_never_enter_and_unknown_symbols_are_dropped() {
    let directory = directory();
    let held = BTreeSet::from([symbol("000005")]);
    let shown = BTreeSet::from([symbol("000006")]);
    let skip = pool::skipped(&held, shown, &directory);
    assert_eq!(
        skip,
        ["000002", "000003", "000004", "000005", "000006"]
            .into_iter()
            .map(symbol)
            .collect()
    );
    let gainers = DiscoverySource::Ranking(RankingKind::TopGainers);
    let amount = DiscoverySource::Ranking(RankingKind::MarketTradingAmount);
    let losers = DiscoverySource::Ranking(RankingKind::TopLosers);
    let input = |code: &str, source: &DiscoverySource| DiscoveryInput {
        symbol: symbol(code),
        source: source.clone(),
        market_cap: None,
    };
    let mut inputs = vec![
        input("000001", &DiscoverySource::News),
        input("000001", &DiscoverySource::Supply),
        input("000001", &gainers),
        input("000001", &amount),
        input("000001", &losers),
        input("999999", &amount),
    ];
    inputs.extend(
        ["000002", "000003", "000004", "000005", "000006"]
            .into_iter()
            .map(|code| input(code, &amount)),
    );
    let chosen = select_discovery_candidates(
        &inputs,
        &skip,
        DiscoveryQuota::DEFAULT,
        DiscoverySeed::new(1),
    );
    assert_eq!(chosen.len(), 2);
    let entrants = pool::entrants(&chosen, &directory);
    assert_eq!(entrants.len(), 1);
    let only = entrants.first().expect("후보");
    assert_eq!(only.target.symbol, symbol("000001"));
    assert_eq!(only.target.market, KnownMarket::Kr);
    assert_eq!(only.target.name.as_str(), "합성 000001");
    assert_eq!(
        only.routes,
        vec![
            pool::Route::TradingAmount,
            pool::Route::Gainers,
            pool::Route::Supply,
            pool::Route::News,
        ]
    );
    assert_eq!(
        pool::entrants(&chosen, &InstrumentDirectory::default()).len(),
        0
    );
}

#[test]
fn collected_disclosures_and_articles_bring_their_linked_listings_into_the_pool() {
    let directory = directory();
    let news = CollectedEntry::News(NewsItem::new(
        NewsSource::Yonhap,
        NormalizedUrl::try_new("https://www.yna.co.kr/view/ABC").expect("주소"),
        UntrustedText::try_new("합성 기사").expect("제목"),
        None,
    ));
    let filing = CollectedEntry::Disclosure(domain::Disclosure::new(
        domain::ReceiptNo::Dart(domain::DartReceiptNo::try_new("20261125000001").expect("접수")),
        NormalizedUrl::try_new("https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261125000001")
            .expect("주소"),
        UntrustedText::try_new("합성 공시").expect("제목"),
        None,
    ));
    let item = |entry: CollectedEntry, ids: &[&str]| ObservedCollectedItem {
        handle: CollectedItemHandle::try_new("handle").expect("핸들"),
        entry,
        published_at: PublicationTime::Known(at(NOW - 60)),
        collected_at: at(NOW),
        instruments: ids
            .iter()
            .map(|id| InstrumentId::try_new(id).expect("식별자"))
            .collect(),
    };
    assert_eq!(
        pool::linked(
            &[
                item(filing, &["inst-000001", "inst-unknown"]),
                item(news, &["000005", "777777"]),
            ],
            &directory
        ),
        vec![
            (symbol("000001"), DiscoverySource::Disclosure),
            (symbol("000005"), DiscoverySource::News),
        ]
    );
}

fn row(kind: EvidenceKind, origin: InformationSource, title: &str) -> CandidateEvidence {
    CandidateEvidence {
        kind,
        source: BriefingSource {
            title: UntrustedText::try_new(title).expect("제목"),
            url: None,
            origin,
            observed_at: at(NOW),
        },
    }
}

#[test]
fn price_and_supply_alone_stop_before_the_ai_and_every_passed_row_names_its_kind() {
    let market = [
        row(EvidenceKind::Quote, InformationSource::Web, "합성 일봉"),
        row(EvidenceKind::Supply, InformationSource::Web, "합성 수급"),
    ];
    assert_eq!(choice(&market), None);
    assert_eq!(choice(&[]), None);
    let article = published(
        row(
            EvidenceKind::Web,
            InformationSource::News(NewsSource::Yonhap),
            "합성 보도",
        )
        .source,
    );
    assert_eq!(article.kind, EvidenceKind::News);
    let filing = published(
        row(
            EvidenceKind::Web,
            InformationSource::Disclosure(domain::DisclosureSource::Dart),
            "합성 공시",
        )
        .source,
    );
    assert_eq!(filing.kind, EvidenceKind::Disclosure);
    let mut rows = market.to_vec();
    rows.push(article);
    rows.push(filing);
    let titles = choice(&rows)
        .expect("공시와 기사가 있는 후보")
        .into_iter()
        .map(|source| source.title.as_untrusted_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        titles,
        vec![
            "시세 · 합성 일봉",
            "수급 · 합성 수급",
            "기사 · 합성 보도",
            "공시 · 합성 공시",
        ]
    );
}

#[test]
fn large_net_buying_is_written_in_korean_units_instead_of_a_digit_run() {
    assert_eq!(evidence::money(krw("3208273246000")), "3.2조 원");
    assert_eq!(evidence::money(krw("-45100000000")), "-451억 원");
    assert_eq!(evidence::money(krw("125")), "125 원");
    let target = TrackedInstrument {
        symbol: symbol("000001"),
        name: DisplayInstrumentName::try_new("합성").expect("이름"),
        market: KnownMarket::Kr,
        aliases: Vec::new(),
    };
    let view = InvestorFlowToolView {
        symbol: symbol("000001"),
        market: KnownMarket::Kr,
        collected_at: at(NOW),
        lines: vec![InvestorFlowToolLine {
            trading_date: at(NOW - 60),
            foreign_net: Some(krw("3208273246000")),
            institution_net: Some(krw("-45100000000")),
            individual_net: None,
            short_selling_ratio: None,
        }],
    };
    let supply = evidence::flows(&view, &target, at(NOW)).expect("수급");
    let text = supply.title.as_untrusted_str();
    assert!(text.contains("외국인 순매수 3.2조 원") && text.contains("기관 순매수 -451억 원"));
    assert!(!text.contains("3208273246000") && !text.contains("45100000000"));
}

#[test]
fn the_shuffle_seed_changes_only_with_the_utc_day() {
    assert_eq!(pool::seed(at(NOW)), pool::seed(at(NOW + 60)));
    assert_ne!(pool::seed(at(NOW)), pool::seed(at(NOW + 86_400)));
    assert_eq!(pool::seed(at(-1)), DiscoverySeed::new(0));
}

#[test]
fn leading_sectors_are_the_first_three_ranked_ones_that_have_a_stored_composition() {
    let id = |raw: &str| domain::SectorId::try_new(raw).expect("업종");
    let composition = |raw: &str| {
        domain::SectorComposition::from_stocks_response(
            id(raw),
            KnownMarket::Kr,
            vec![domain::SectorStockRow {
                symbol: symbol("000001"),
                currency: Currency::Krw,
                market_capitalization: None,
                trading_amount: None,
            }],
            at(NOW),
        )
        .expect("업종 구성")
    };
    let stored = ["bio", "chips", "ships", "banks", "autos"].map(composition);
    let ranked = ["minor-only", "ships", "bio", "unknown", "autos", "banks"].map(id);
    assert_eq!(
        pool::members_of_leading(&ranked, &stored)
            .iter()
            .map(|found| found.sector().clone())
            .collect::<Vec<_>>(),
        vec![id("ships"), id("bio"), id("autos")]
    );
    assert_eq!(pool::members_of_leading(&[], &stored), Vec::new());
    assert_eq!(pool::members_of_leading(&ranked, &[]), Vec::new());
}

fn dart(receipt: &str, title: &str, ids: &[&str]) -> ObservedCollectedItem {
    ObservedCollectedItem {
        handle: CollectedItemHandle::try_new("handle").expect("핸들"),
        entry: CollectedEntry::Disclosure(domain::Disclosure::new(
            domain::ReceiptNo::Dart(domain::DartReceiptNo::try_new(receipt).expect("접수")),
            NormalizedUrl::try_new(&format!(
                "https://dart.fss.or.kr/dsaf001/main.do?rcpNo={receipt}"
            ))
            .expect("주소"),
            UntrustedText::try_new(title).expect("제목"),
            None,
        )),
        published_at: PublicationTime::Known(at(NOW - 60)),
        collected_at: at(NOW),
        instruments: ids
            .iter()
            .map(|id| InstrumentId::try_new(id).expect("식별자"))
            .collect(),
    }
}

#[test]
fn listings_with_an_urgent_filing_are_kept_out_whatever_list_they_came_from() {
    let directory = directory();
    let news = ObservedCollectedItem {
        entry: CollectedEntry::News(NewsItem::new(
            NewsSource::Yonhap,
            NormalizedUrl::try_new("https://www.yna.co.kr/view/ABC").expect("주소"),
            UntrustedText::try_new("관리종목 지정 우려 기사").expect("제목"),
            None,
        )),
        ..dart("20261125000009", "기사 자리", &["inst-000006"])
    };
    let flagged = pool::cautioned(
        &[
            dart("20261125000001", "관리종목 지정", &["inst-000001"]),
            dart(
                "20261125000002",
                "투자주의종목 지정",
                &["000005", "inst-unknown"],
            ),
            dart("20261125000003", "단일판매ㆍ공급계약체결", &["inst-000004"]),
            news,
        ],
        &directory,
    );
    assert_eq!(flagged, [symbol("000001"), symbol("000005")].into());
    for title in [
        "투자경고종목 지정예고",
        "투자위험종목 지정",
        "주권매매거래정지",
    ] {
        assert_eq!(
            pool::cautioned(
                &[dart("20261125000004", title, &["inst-000006"])],
                &directory
            ),
            [symbol("000006")].into()
        );
    }
    assert_eq!(pool::cautioned(&[], &directory), BTreeSet::new());
}

#[test]
fn the_listed_set_is_every_symbol_of_the_instrument_directory() {
    assert_eq!(
        pool::listed(&directory()),
        ["000001", "000002", "000003", "000004", "000005", "000006"]
            .into_iter()
            .map(symbol)
            .collect()
    );
    assert_eq!(
        pool::listed(&InstrumentDirectory::default()),
        BTreeSet::new()
    );
}
