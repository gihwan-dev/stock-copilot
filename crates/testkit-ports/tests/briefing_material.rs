#[cfg(test)]
mod tests {
    use application::{
        AccountNotice, BriefingMaterialSource, CollectedEntry, CollectedItemHandle,
        CollectedItemReads, CollectedKind, HoldingsBriefingMaterial, MarketFigures,
        MarketOverviewToolView, ObservedCollectedItem, OverviewItem, OverviewToolLine,
        OverviewUnit, PortfolioRepository, PublicationTime, SystemFailure, SystemPort,
        SystemPortError, ValueProvenance, WriteCompleted,
    };
    use domain::{
        AccountId, BriefingKind, BriefingRate, BriefingWindow, BuyingPower, Currency, FigureGap,
        FxPair, FxRate, FxRateKind, FxSource, InformationSource, InstrumentId, Money, Nanosecond,
        NewsItem, NewsSource, NormalizedUrl, NumericInput, OffsetSeconds, Portfolio, Ratio, Symbol,
        SyncOutcome, SyncRecord, TimeInterval, Timestamp, UnixSeconds, UntrustedText,
        briefing_window,
    };
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    use testkit_ports::memory::{MemoryMarketDataRepository, MemoryReply};
    use testkit_ports::scripted::ScriptedMarketInfo;
    use testkit_ports::tool_read_fakes::FixedMarketToolReads;

    fn run<F: Future>(future: F) -> F::Output {
        let mut pinned = std::pin::pin!(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("즉시 완료"),
        }
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn now() -> Timestamp {
        at(1_795_995_600)
    }

    fn input(value: &str) -> NumericInput {
        NumericInput::try_new(value).expect("입력")
    }

    fn money(value: &str, currency: Currency) -> Money {
        Money::parse(&input(value), currency).expect("금액")
    }

    fn ratio(value: &str) -> Ratio {
        Ratio::parse(&input(value)).expect("비율")
    }

    fn symbol(value: &str) -> Symbol {
        Symbol::try_new(value).expect("종목")
    }

    struct Held<'a> {
        code: &'a str,
        name: Option<&'a str>,
        currency: Currency,
        valuation: &'a str,
        daily: &'a str,
        rate: &'a str,
    }

    fn holding(held: &Held<'_>) -> domain::Holding {
        let domestic = held.currency == Currency::Krw;
        let master = domain::MasterInstrument::try_new(domain::MasterInstrumentRow {
            listing_market: domain::MasterCode::try_new(if domestic { "KOSPI" } else { "NASDAQ" })
                .expect("시장"),
            instrument_id: InstrumentId::try_new(held.code).expect("ID"),
            symbol: symbol(held.code),
            name: domain::DisplayInstrumentName::try_new("마스터 이름").expect("이름"),
            security_type: domain::MasterSecurityType::from_code(
                domain::MasterCode::try_new("STOCK").expect("종류"),
            ),
            currency: held.currency,
            listing_status: domain::ListingStatus::Active,
            common_share: domain::CommonShare::Common,
            korean_detail: domestic.then_some(domain::KoreanMasterDetail {
                liquidation: domain::LiquidationTrading::Regular,
                krx: domain::TradingSuspension::Clear,
                nxt: domain::NxtTrading::Unsupported,
            }),
            observed_at: now(),
        })
        .expect("마스터");
        let reported = domain::ReportedHolding::new(
            money(held.valuation, held.currency),
            money("0", held.currency),
            ratio("0"),
        )
        .expect("보고")
        .with_daily_profit_loss(domain::DailyProfitLoss::new(
            money(held.daily, held.currency),
            ratio(held.rate),
        ))
        .expect("일간");
        let plain = domain::Holding::new(
            master.order_instrument().expect("종목"),
            domain::Quantity::parse(&input("1")).expect("수량"),
            domain::AcquisitionPrice::try_new(money("1", held.currency)).expect("원가"),
            domain::HoldingObservation::new(None, Some(reported), now()),
        )
        .expect("보유");
        match held.name {
            Some(name) => plain
                .with_reported_name(domain::DisplayInstrumentName::try_new(name).expect("이름")),
            None => plain,
        }
    }

    fn portfolio(items: Vec<domain::Holding>) -> Portfolio {
        Portfolio::new(
            items,
            BuyingPower::new(money("1", Currency::Krw), now()),
            BuyingPower::new(money("1", Currency::Usd), now()),
        )
        .expect("포트폴리오")
    }

    struct Portfolios {
        outcomes: BTreeMap<AccountId, SyncOutcome<Portfolio>>,
        received: Timestamp,
    }

    impl Portfolios {
        fn new(outcomes: BTreeMap<AccountId, SyncOutcome<Portfolio>>) -> Self {
            Self {
                outcomes,
                received: now(),
            }
        }
    }

    impl PortfolioRepository for Portfolios {
        fn record(
            &self,
            _account: &AccountId,
            _record: &SyncRecord<Portfolio>,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Ok(WriteCompleted))
        }
        fn latest(
            &self,
            account: &AccountId,
        ) -> impl Future<Output = Result<Option<SyncRecord<Portfolio>>, SystemPortError>> + Send
        {
            std::future::ready(Ok(self
                .outcomes
                .get(account)
                .map(|outcome| SyncRecord::new(self.received, outcome.clone()))))
        }
    }

    struct Kept(Option<SyncRecord<Portfolio>>);

    impl application::ReceivedPortfolios for Kept {
        fn latest_received(
            &self,
            _account: &AccountId,
        ) -> impl Future<Output = Result<Option<SyncRecord<Portfolio>>, SystemPortError>> + Send
        {
            std::future::ready(Ok(self.0.clone()))
        }
    }

    struct Collected {
        news: Result<Vec<ObservedCollectedItem>, SystemPortError>,
        filings: Result<Vec<ObservedCollectedItem>, SystemPortError>,
    }

    impl CollectedItemReads for Collected {
        fn collected_since(
            &self,
            kind: CollectedKind,
            _since: Timestamp,
        ) -> impl Future<Output = Result<Vec<ObservedCollectedItem>, SystemPortError>> + Send
        {
            std::future::ready(match kind {
                CollectedKind::News => self.news.clone(),
                CollectedKind::Disclosure => self.filings.clone(),
            })
        }

        fn collected_item(
            &self,
            _handle: &CollectedItemHandle,
        ) -> impl Future<Output = Result<Option<ObservedCollectedItem>, SystemPortError>> + Send
        {
            std::future::ready(Ok(None))
        }
    }

    fn linked(codes: &[&str]) -> Vec<InstrumentId> {
        codes
            .iter()
            .map(|code| InstrumentId::try_new(code).expect("ID"))
            .collect()
    }

    fn article(path: &str, code: &str, published_at: PublicationTime) -> ObservedCollectedItem {
        ObservedCollectedItem {
            handle: CollectedItemHandle::try_new(&format!("news-{}", path.to_lowercase()))
                .expect("핸들"),
            entry: CollectedEntry::News(NewsItem::new(
                NewsSource::Yonhap,
                NormalizedUrl::try_new(&format!("https://example.com/{path}")).expect("주소"),
                UntrustedText::try_new(path).expect("제목"),
                None,
            )),
            published_at,
            collected_at: now(),
            instruments: linked(&[code]),
        }
    }

    fn hours_ago(hours: i64) -> Timestamp {
        at(1_795_995_600_i64.saturating_sub(hours.saturating_mul(3_600)))
    }

    fn articles(codes: &[&str]) -> Vec<ObservedCollectedItem> {
        codes
            .iter()
            .flat_map(|code| {
                (0_i64..7_i64).rev().map(move |index| {
                    article(
                        &format!("{code}-{index}"),
                        code,
                        PublicationTime::Known(hours_ago(index)),
                    )
                })
            })
            .collect()
    }

    fn filing(
        receipt: &str,
        title: &str,
        codes: &[&str],
        published: Timestamp,
    ) -> ObservedCollectedItem {
        ObservedCollectedItem {
            handle: CollectedItemHandle::try_new(&format!("filing-{receipt}")).expect("핸들"),
            entry: CollectedEntry::Disclosure(domain::Disclosure::new(
                domain::ReceiptNo::Dart(domain::DartReceiptNo::try_new(receipt).expect("접수번호")),
                NormalizedUrl::try_new(&format!("https://dart.example/{receipt}")).expect("주소"),
                UntrustedText::try_new(title).expect("제목"),
                None,
            )),
            published_at: PublicationTime::Known(published),
            collected_at: now(),
            instruments: linked(codes),
        }
    }

    fn collected(filings: Vec<ObservedCollectedItem>) -> Collected {
        Collected {
            news: Ok(articles(&["005930", "AAPL"])),
            filings: Ok(filings),
        }
    }

    fn week(until: Timestamp) -> BriefingWindow {
        briefing_window(None, until)
    }

    fn mid_rate() -> FxRate {
        FxRate::parse(
            &input("1000"),
            FxPair::UsdKrw,
            FxRateKind::Mid,
            TimeInterval::try_new(at(1_795_990_000), at(1_796_000_000)).expect("구간"),
            FxSource::TossOpenApi,
        )
        .expect("환율")
    }

    fn rates(reply: Result<Option<FxRate>, SystemPortError>) -> MemoryMarketDataRepository {
        let repository = MemoryMarketDataRepository::default();
        for _ in 0_u8..3_u8 {
            repository.script_fx_rate().push(MemoryReply::Return(reply));
        }
        repository
    }

    fn overview() -> MarketOverviewToolView {
        MarketOverviewToolView {
            lines: vec![OverviewToolLine {
                item: OverviewItem::UsdKrw,
                unit: OverviewUnit::KrwPerUsd,
                value: ratio("1385.2"),
                change_rate: Some(ratio("0")),
                provenance: ValueProvenance::Official,
                collected_at: now(),
            }],
            sessions: Vec::new(),
        }
    }

    fn accounts() -> Portfolios {
        Portfolios::new(BTreeMap::from([
            (
                AccountId::new(1),
                SyncOutcome::Complete(portfolio(vec![
                    holding(&Held {
                        code: "005930",
                        name: Some("삼성전자"),
                        currency: Currency::Krw,
                        valuation: "600000",
                        daily: "-6000",
                        rate: "-0.01",
                    }),
                    holding(&Held {
                        code: "AAPL",
                        name: None,
                        currency: Currency::Usd,
                        valuation: "300",
                        daily: "3",
                        rate: "0.01",
                    }),
                ])),
            ),
            (
                AccountId::new(2),
                SyncOutcome::Partial(portfolio(vec![holding(&Held {
                    code: "AAPL",
                    name: Some("애플"),
                    currency: Currency::Usd,
                    valuation: "100",
                    daily: "1",
                    rate: "0.01",
                })])),
            ),
            (AccountId::new(3), SyncOutcome::Failed),
            (AccountId::new(4), SyncOutcome::AccessBlocked),
        ]))
    }

    fn all() -> [AccountId; 5] {
        [
            AccountId::new(1),
            AccountId::new(2),
            AccountId::new(3),
            AccountId::new(4),
            AccountId::new(5),
        ]
    }

    const DAY: i64 = 86_400;
    const KR_OPEN: i64 = 1_795_910_400;
    const US_OPEN: i64 = 1_795_962_600;

    fn kst(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    fn regular(open: i64) -> domain::SessionData {
        domain::SessionData::try_new(
            TimeInterval::try_new(kst(open), kst(open.saturating_add(23_400))).expect("구간"),
            None,
        )
        .expect("세션")
    }

    fn row(
        market: domain::KnownMarket,
        open: i64,
        session: Option<domain::SessionData>,
    ) -> domain::MarketSession {
        domain::MarketSession::try_new(
            kst(open).offset_calendar_date(),
            match market {
                domain::KnownMarket::Kr => domain::SessionInformation::Kr {
                    pre_market: None,
                    regular_market: session,
                    after_market: None,
                },
                domain::KnownMarket::Us => domain::SessionInformation::Us {
                    day_market: None,
                    pre_market: None,
                    regular_market: session,
                    after_market: None,
                },
            },
        )
        .expect("달력 행")
    }

    fn calendar(market: domain::KnownMarket, open: i64) -> domain::MarketCalendar {
        domain::MarketCalendar::try_new(
            row(market, open.saturating_sub(DAY), None),
            row(market, open, Some(regular(open))),
            row(market, open.saturating_add(DAY), None),
        )
        .expect("달력")
    }

    fn sessions(
        kr: &Result<domain::MarketCalendar, application::PortError>,
        us: &Result<domain::MarketCalendar, application::PortError>,
    ) -> ScriptedMarketInfo {
        let info = ScriptedMarketInfo::default();
        for _ in 0_u8..4_u8 {
            info.script_calendar().push(kr.clone());
            info.script_calendar().push(us.clone());
        }
        info
    }

    fn open_sessions() -> ScriptedMarketInfo {
        sessions(
            &Ok(calendar(domain::KnownMarket::Kr, KR_OPEN)),
            &Ok(calendar(domain::KnownMarket::Us, US_OPEN)),
        )
    }

    fn material_with(
        info: &ScriptedMarketInfo,
        at_time: Timestamp,
    ) -> application::BriefingMaterial {
        let portfolios = accounts();
        let market = rates(Ok(Some(mid_rate())));
        let overview_reads = FixedMarketToolReads::default();
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &collected(Vec::new()),
            rates: &market,
            overview: &overview_reads,
            calendars: info,
            accounts: &all(),
        };
        run(source.material(BriefingKind::ClosingReview, week(at_time))).expect("자료")
    }

    fn daily_gaps(
        material: &application::BriefingMaterial,
        code: &str,
    ) -> Vec<Result<BriefingRate, FigureGap>> {
        let found = material.figures.of(&symbol(code)).expect("종목");
        vec![found.change(), found.contribution()]
    }

    #[test]
    fn account_data_received_before_the_close_gives_no_daily_figures() {
        let portfolios = Portfolios {
            received: kst(KR_OPEN.saturating_add(100)),
            ..accounts()
        };
        let market = rates(Ok(Some(mid_rate())));
        let overview_reads = FixedMarketToolReads::default();
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &collected(Vec::new()),
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &all(),
        };
        let material =
            run(source.material(BriefingKind::ClosingReview, week(now()))).expect("자료");
        for code in ["005930", "AAPL"] {
            assert_eq!(
                daily_gaps(&material, code),
                vec![Err(FigureGap::StaleAccount), Err(FigureGap::StaleAccount)],
                "{code}"
            );
        }
        assert_eq!(
            material
                .figures
                .of(&symbol("005930"))
                .expect("삼성전자")
                .weight(),
            Ok(known("0.6"))
        );
        assert_eq!(material.figures.total_daily(), Err(FigureGap::StaleAccount));
    }

    #[test]
    fn a_market_whose_last_regular_session_is_older_than_a_day_gives_no_daily_figures() {
        let weekend = sessions(
            &Ok(calendar(
                domain::KnownMarket::Kr,
                KR_OPEN.saturating_sub(DAY),
            )),
            &Ok(calendar(domain::KnownMarket::Us, US_OPEN)),
        );
        let material = material_with(&weekend, now());
        assert_eq!(
            daily_gaps(&material, "005930"),
            vec![Err(FigureGap::MarketClosed), Err(FigureGap::MarketClosed)]
        );
        assert_eq!(
            daily_gaps(&material, "AAPL"),
            vec![Ok(known("0.01")), Ok(known("0.004"))],
            "장이 열렸던 미국 종목 수치는 그대로 남는다"
        );
        assert_eq!(material.figures.total_daily(), Err(FigureGap::MarketClosed));
    }

    #[test]
    fn a_missing_calendar_gives_no_daily_figures_for_that_market_only() {
        let failure = application::PortError::new(
            application::ReadEndpoint::Instruments,
            application::HttpStatus::NotReceived,
            application::PortErrorKind::Unavailable {
                cause: application::UnavailableCause::Network,
                retry: application::RetryDelay::Unknown,
            },
        );
        let blind = sessions(
            &Ok(calendar(domain::KnownMarket::Kr, KR_OPEN)),
            &Err(failure),
        );
        let material = material_with(&blind, now());
        assert_eq!(
            daily_gaps(&material, "AAPL"),
            vec![
                Err(FigureGap::SessionUnknown),
                Err(FigureGap::SessionUnknown)
            ]
        );
        assert_eq!(
            material
                .figures
                .of(&symbol("005930"))
                .expect("삼성전자")
                .change(),
            Ok(known("-0.01"))
        );
    }

    #[test]
    fn listed_holdings_carry_their_market_and_evidence_coverage() {
        let material = material_with(&open_sessions(), now());
        let listed: Vec<_> = material
            .holdings
            .iter()
            .map(|holding| (holding.symbol.as_str(), holding.market, holding.coverage))
            .collect();
        assert_eq!(
            listed,
            vec![
                (
                    "005930",
                    Some(domain::KnownMarket::Kr),
                    application::EvidenceCoverage::Collected
                ),
                (
                    "AAPL",
                    Some(domain::KnownMarket::Us),
                    application::EvidenceCoverage::Collected
                ),
            ]
        );
    }

    fn ranked_holdings() -> Vec<domain::Holding> {
        let mut items: Vec<domain::Holding> = (0_u8..20_u8)
            .map(|index| {
                holding(&Held {
                    code: &format!("1000{index:02}"),
                    name: None,
                    currency: Currency::Krw,
                    valuation: "1000",
                    daily: "10",
                    rate: "0.01",
                })
            })
            .collect();
        items.push(holding(&Held {
            code: "900001",
            name: None,
            currency: Currency::Krw,
            valuation: "1000000",
            daily: "-50000",
            rate: "-0.004",
        }));
        items.push(holding(&Held {
            code: "900002",
            name: None,
            currency: Currency::Krw,
            valuation: "1000",
            daily: "1",
            rate: "0.5",
        }));
        items
    }

    fn ranked_collected() -> Collected {
        let codes: Vec<String> = (0_u8..20_u8)
            .map(|index| format!("1000{index:02}"))
            .chain(["900001".to_owned(), "900002".to_owned()])
            .collect();
        let names: Vec<&str> = codes.iter().map(String::as_str).collect();
        Collected {
            news: Ok(articles(&names)),
            filings: Ok(vec![filing(
                "20261202000009",
                "주요사항보고서(유무상증자결정)",
                &["900002"],
                hours_ago(3),
            )]),
        }
    }

    #[test]
    fn evidence_goes_to_the_twenty_largest_contributions_and_the_rest_are_marked() {
        let items = ranked_holdings();
        let portfolios = Portfolios::new(BTreeMap::from([(
            AccountId::new(1),
            SyncOutcome::Complete(portfolio(items)),
        )]));
        let market = rates(Ok(Some(mid_rate())));
        let overview_reads = FixedMarketToolReads::default();
        let found = ranked_collected();
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &found,
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &[AccountId::new(1)],
        };
        let material =
            run(source.material(BriefingKind::ClosingReview, week(now()))).expect("자료");
        let skipped: Vec<&str> = material
            .holdings
            .iter()
            .filter(|holding| holding.coverage == application::EvidenceCoverage::Skipped)
            .map(|holding| holding.symbol.as_str())
            .collect();
        assert_eq!(skipped, vec!["100019", "900002"]);
        assert_eq!(material.holdings.len(), 22);
        assert!(
            material
                .evidence
                .iter()
                .any(|evidence| evidence.owner == Some(symbol("900001"))),
            "손익 기여가 가장 큰 종목은 심볼 순서가 뒤여도 자료를 받는다"
        );
        assert!(
            material
                .evidence
                .iter()
                .all(|evidence| evidence.owner != Some(symbol("900002"))),
            "손익률만 큰 종목은 자료 대상이 아니다"
        );
        assert_eq!(
            material
                .filings
                .iter()
                .map(|risk| (risk.owner.as_str(), risk.title.as_untrusted_str()))
                .collect::<Vec<_>>(),
            vec![("900002", "주요사항보고서(유무상증자결정)")],
            "자료 대상이 아닌 종목의 공시도 위험 공시 판정에는 들어간다"
        );
    }

    fn filed_titles(
        previous: Option<Timestamp>,
        filings: Vec<ObservedCollectedItem>,
    ) -> Vec<String> {
        let portfolios = accounts();
        let market = rates(Ok(Some(mid_rate())));
        let overview_reads = FixedMarketToolReads::default();
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &collected(filings),
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &all(),
        };
        run(source.material(
            BriefingKind::ClosingReview,
            briefing_window(previous, now()),
        ))
        .expect("자료")
        .filings
        .iter()
        .map(|found| found.title.as_untrusted_str().to_owned())
        .collect()
    }

    fn edge_filings(since: i64) -> Vec<ObservedCollectedItem> {
        [
            ("20260801000001", "석 달 전 유상증자결정", 1_788_000_000_i64),
            (
                "20261201000002",
                "기간 1초 전 유상증자결정",
                since.saturating_sub(1),
            ),
            ("20261201000003", "기간 시작 유상증자결정", since),
            ("20261202000004", "지금 유상증자결정", 1_795_995_600_i64),
            ("20261202000005", "1초 뒤 유상증자결정", 1_795_995_601_i64),
        ]
        .into_iter()
        .map(|(receipt, title, seconds)| filing(receipt, title, &["005930"], at(seconds)))
        .collect()
    }

    #[test]
    fn only_filings_received_since_the_previous_briefing_reach_the_risk_check() {
        let previous = 1_795_909_200_i64;
        assert_eq!(
            filed_titles(Some(at(previous)), edge_filings(previous)),
            vec!["지금 유상증자결정", "기간 시작 유상증자결정"]
        );
    }

    #[test]
    fn without_a_previous_briefing_filings_of_the_last_seven_days_reach_the_risk_check() {
        let week_ago = 1_795_995_600_i64.saturating_sub(7_i64.saturating_mul(DAY));
        assert_eq!(
            filed_titles(None, edge_filings(week_ago)),
            vec!["지금 유상증자결정", "기간 시작 유상증자결정"]
        );
    }

    #[test]
    fn news_is_the_newest_five_inside_the_window_dated_by_publication_or_collection() {
        let portfolios = accounts();
        let market = rates(Ok(Some(mid_rate())));
        let overview_reads = FixedMarketToolReads::default();
        let mut news = articles(&["005930"]);
        news.push(article(
            "old",
            "005930",
            PublicationTime::Known(hours_ago(200)),
        ));
        news.push(article("undated", "005930", PublicationTime::NotProvided));
        news.push(article(
            "ex-dividend",
            "AAPL",
            PublicationTime::Known(hours_ago(1)),
        ));
        let items = Collected {
            news: Ok(news),
            filings: Ok(Vec::new()),
        };
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &items,
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &all(),
        };
        let material =
            run(source.material(BriefingKind::ClosingReview, week(now()))).expect("자료");
        let titles: Vec<&str> = material
            .evidence
            .iter()
            .filter(|evidence| evidence.owner == Some(symbol("005930")))
            .map(|evidence| evidence.source.title.as_untrusted_str())
            .collect();
        assert_eq!(
            titles,
            vec!["005930-0", "undated", "005930-1", "005930-2", "005930-3"]
        );
        assert_eq!(
            material.filings,
            Vec::new(),
            "기사는 판정용 공시에 들지 않는다"
        );
    }

    fn known(value: &str) -> BriefingRate {
        BriefingRate::from_ratio(ratio(value))
    }

    fn morning_material() -> application::BriefingMaterial {
        let portfolios = accounts();
        let market = rates(Ok(Some(mid_rate())));
        let overview_reads = FixedMarketToolReads::default().with_overview(Ok(Some(overview())));
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &collected(vec![
                filing(
                    "20261201000001",
                    "분기보고서",
                    &["005930", "AAPL"],
                    hours_ago(30),
                ),
                filing(
                    "20261202000002",
                    "주요사항보고서(유상증자결정)",
                    &["005930", "AAPL"],
                    hours_ago(6),
                ),
            ]),
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &all(),
        };
        run(source.material(BriefingKind::Morning, week(now()))).expect("자료")
    }

    #[test]
    fn material_lists_holdings_with_names_and_figures_across_accounts() {
        let material = morning_material();
        let listed: Vec<(&str, Option<&str>)> = material
            .holdings
            .iter()
            .map(|holding| {
                (
                    holding.symbol.as_str(),
                    holding
                        .name
                        .as_ref()
                        .map(domain::DisplayInstrumentName::as_str),
                )
            })
            .collect();
        assert_eq!(
            listed,
            vec![("005930", Some("삼성전자")), ("AAPL", Some("애플"))]
        );
        let samsung = material.figures.of(&symbol("005930")).expect("삼성전자");
        assert_eq!(samsung.change(), Ok(known("-0.01")));
        assert_eq!(samsung.contribution(), Ok(known("-0.006")));
        assert_eq!(samsung.weight(), Ok(known("0.6")));
        let apple = material.figures.of(&symbol("AAPL")).expect("애플");
        assert_eq!(apple.contribution(), Ok(known("0.004")));
        assert_eq!(apple.weight(), Ok(known("0.4")));
        assert_eq!(
            material.figures.total_daily(),
            Ok(money("-2000", Currency::Krw))
        );
    }

    #[test]
    fn material_numbers_evidence_per_holding_and_adds_market_lines() {
        let material = morning_material();
        let titles = |code: &str| -> Vec<String> {
            material
                .evidence
                .iter()
                .filter(|evidence| evidence.owner == Some(symbol(code)))
                .map(|evidence| evidence.source.title.as_untrusted_str().to_owned())
                .collect()
        };
        assert_eq!(
            titles("005930"),
            vec![
                "005930-0",
                "005930-1",
                "005930-2",
                "005930-3",
                "005930-4",
                "주요사항보고서(유상증자결정)",
                "분기보고서",
            ]
        );
        assert_eq!(titles("AAPL").len(), 5, "같은 공시는 한 번만 붙는다");
        assert_eq!(
            material.evidence[5].source.origin,
            InformationSource::Disclosure(domain::DisclosureSource::Dart)
        );
        assert_eq!(
            material.market,
            MarketFigures::Listed(vec![
                UntrustedText::try_new("시장: 원/달러 1385.20원 (0.00%)").expect("문장")
            ])
        );
        assert_eq!(material.evidence[0].source.observed_at, now());
        assert_eq!(
            material.filings.len(),
            4,
            "판정용 공시는 종목마다 모두 남는다"
        );
        assert_eq!(
            material.evidence[0]
                .source
                .url
                .as_ref()
                .map(NormalizedUrl::as_str),
            Some("https://example.com/005930-0")
        );
    }

    #[test]
    fn pre_us_check_lists_and_weighs_only_us_holdings() {
        let portfolios = accounts();
        let market = rates(Ok(Some(mid_rate())));
        let overview_reads = FixedMarketToolReads::default();
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &collected(Vec::new()),
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &all(),
        };
        let material = run(source.material(BriefingKind::PreUsMarket, week(now()))).expect("자료");
        assert_eq!(
            material
                .holdings
                .iter()
                .map(|holding| holding.symbol.as_str())
                .collect::<Vec<_>>(),
            vec!["AAPL"]
        );
        let apple = material.figures.of(&symbol("AAPL")).expect("애플");
        assert_eq!(apple.weight(), Ok(known("1")));
        assert_eq!(apple.contribution(), Ok(known("0.01")));
        assert_eq!(material.figures.of(&symbol("005930")), None);
        assert_eq!(
            material.figures.total_daily(),
            Ok(money("4000", Currency::Krw))
        );
        assert_eq!(material.figures.scope(), domain::TotalScope::Whole);
        assert!(
            material
                .evidence
                .iter()
                .all(|evidence| evidence.owner == Some(symbol("AAPL")))
        );
        assert_eq!(material.market, MarketFigures::Unavailable);
    }

    #[test]
    fn closing_review_has_no_market_lines_and_a_missing_rate_empties_only_usd_holdings() {
        let portfolios = accounts();
        let market = rates(Ok(None));
        let overview_reads = FixedMarketToolReads::default().with_overview(Ok(Some(overview())));
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &collected(Vec::new()),
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &all(),
        };
        let material =
            run(source.material(BriefingKind::ClosingReview, week(now()))).expect("자료");
        assert_eq!(material.market, MarketFigures::NotIncluded);
        assert_eq!(material.holdings.len(), 2);
        let samsung = material.figures.of(&symbol("005930")).expect("삼성전자");
        assert_eq!(samsung.contribution(), Ok(known("-0.01")));
        assert_eq!(samsung.weight(), Ok(known("1")));
        let apple = material.figures.of(&symbol("AAPL")).expect("애플");
        assert_eq!(apple.contribution(), Err(FigureGap::ExchangeRate));
        assert_eq!(apple.weight(), Err(FigureGap::ExchangeRate));
        assert_eq!(material.figures.scope(), domain::TotalScope::Partial);
        assert_eq!(material.figures.total_daily(), Err(FigureGap::ExchangeRate));
    }

    #[test]
    fn storage_failures_stop_the_material() {
        let failure = SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData);
        let portfolios = accounts();
        let overview_reads = FixedMarketToolReads::default();
        let healthy = rates(Ok(Some(mid_rate())));
        let broken_rates = rates(Err(failure));
        let broken = |news: bool| Collected {
            news: if news { Err(failure) } else { Ok(Vec::new()) },
            filings: if news { Ok(Vec::new()) } else { Err(failure) },
        };
        let cases = [
            (broken(true), &healthy),
            (broken(false), &healthy),
            (collected(Vec::new()), &broken_rates),
        ];
        for (items, market) in &cases {
            let source = HoldingsBriefingMaterial {
                portfolios: &portfolios,
                received: &Kept(None),
                collected: items,
                rates: *market,
                overview: &overview_reads,
                calendars: &open_sessions(),
                accounts: &all(),
            };
            assert_eq!(
                run(source.material(BriefingKind::Morning, week(now()))).expect_err("실패"),
                failure
            );
        }
    }

    #[test]
    fn an_account_whose_last_sync_failed_keeps_its_last_received_holdings() {
        let portfolios =
            Portfolios::new(BTreeMap::from([(AccountId::new(3), SyncOutcome::Failed)]));
        let earlier = SyncRecord::new(
            kst(KR_OPEN.saturating_add(100)),
            SyncOutcome::Complete(portfolio(vec![holding(&Held {
                code: "005930",
                name: Some("삼성전자"),
                currency: Currency::Krw,
                valuation: "600000",
                daily: "-6000",
                rate: "-0.01",
            })])),
        );
        let market = rates(Ok(Some(mid_rate())));
        let overview_reads = FixedMarketToolReads::default();
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(Some(earlier)),
            collected: &collected(Vec::new()),
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &all(),
        };
        let material =
            run(source.material(BriefingKind::ClosingReview, week(now()))).expect("자료");
        assert_eq!(material.holdings.len(), 1);
        let samsung = material.figures.of(&symbol("005930")).expect("삼성전자");
        assert_eq!(samsung.weight(), Ok(known("1")));
        assert_eq!(samsung.change(), Err(FigureGap::StaleAccount));
        let none = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &collected(Vec::new()),
            rates: &rates(Ok(Some(mid_rate()))),
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &all(),
        };
        assert_eq!(
            run(none.material(BriefingKind::ClosingReview, week(now())))
                .expect("자료")
                .holdings,
            Vec::new()
        );
    }

    struct Lost;

    impl application::ReceivedPortfolios for Lost {
        fn latest_received(
            &self,
            _account: &AccountId,
        ) -> impl Future<Output = Result<Option<SyncRecord<Portfolio>>, SystemPortError>> + Send
        {
            std::future::ready(Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData,
            )))
        }
    }

    fn gathered<Received: application::ReceivedPortfolios>(
        portfolios: &Portfolios,
        received: &Received,
        accounts: &[AccountId],
    ) -> Result<application::BriefingMaterial, SystemPortError> {
        let source = HoldingsBriefingMaterial {
            portfolios,
            received,
            collected: &collected(Vec::new()),
            rates: &rates(Ok(Some(mid_rate()))),
            overview: &FixedMarketToolReads::default(),
            calendars: &open_sessions(),
            accounts,
        };
        run(source.material(BriefingKind::ClosingReview, week(now())))
    }

    fn earlier() -> SyncRecord<Portfolio> {
        SyncRecord::new(
            kst(KR_OPEN.saturating_add(100)),
            SyncOutcome::Complete(portfolio(vec![holding(&Held {
                code: "005930",
                name: Some("삼성전자"),
                currency: Currency::Krw,
                valuation: "600000",
                daily: "-6000",
                rate: "-0.01",
            })])),
        )
    }

    #[test]
    fn a_blocked_account_keeps_its_last_received_holdings_and_says_it_is_blocked() {
        let blocked = Portfolios::new(BTreeMap::from([(
            AccountId::new(4),
            SyncOutcome::AccessBlocked,
        )]));
        let only = [AccountId::new(4)];
        let kept = gathered(&blocked, &Kept(Some(earlier())), &only).expect("자료");
        assert_eq!(kept.holdings.len(), 1);
        assert_eq!(kept.account, AccountNotice::AccessBlocked);
        let bare = gathered(&blocked, &Kept(None), &only).expect("자료");
        assert_eq!(bare.holdings, Vec::new());
        assert_eq!(bare.account, AccountNotice::AccessBlocked);
    }

    #[test]
    fn the_account_notice_tells_why_holdings_are_missing_or_old() {
        let failed = Portfolios::new(BTreeMap::from([(AccountId::new(3), SyncOutcome::Failed)]));
        let third = [AccountId::new(3)];
        assert_eq!(
            gathered(&failed, &Kept(Some(earlier())), &third)
                .expect("자료")
                .account,
            AccountNotice::SyncFailed
        );
        let bare = gathered(&failed, &Kept(None), &third).expect("자료");
        assert_eq!(bare.holdings, Vec::new());
        assert_eq!(bare.account, AccountNotice::SyncFailed);
        let unseen = gathered(&failed, &Kept(None), &[AccountId::new(5)]).expect("자료");
        assert_eq!(unseen.account, AccountNotice::NotReceived);
        assert_eq!(
            gathered(&failed, &Kept(None), &[]).expect("자료").account,
            AccountNotice::NotConnected
        );
        let healthy = [AccountId::new(1), AccountId::new(2)];
        assert_eq!(
            gathered(&accounts(), &Kept(None), &healthy)
                .expect("자료")
                .account,
            AccountNotice::Ready
        );
        assert_eq!(
            gathered(&accounts(), &Kept(None), &all())
                .expect("자료")
                .account,
            AccountNotice::AccessBlocked
        );
    }

    #[test]
    fn a_failure_reading_the_last_received_holdings_stops_the_material() {
        let failed = Portfolios::new(BTreeMap::from([(AccountId::new(3), SyncOutcome::Failed)]));
        assert_eq!(
            gathered(&failed, &Lost, &[AccountId::new(3)]),
            Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData
            ))
        );
        let healthy = [AccountId::new(1), AccountId::new(2)];
        assert_eq!(
            gathered(&accounts(), &Lost, &healthy).map(|material| material.account),
            Ok(AccountNotice::Ready)
        );
    }

    #[test]
    fn an_article_linked_to_two_holdings_is_numbered_once_for_the_higher_ranked_one() {
        let portfolios = accounts();
        let market = rates(Ok(Some(mid_rate())));
        let overview_reads = FixedMarketToolReads::default();
        let mut shared = article("shared", "005930", PublicationTime::Known(hours_ago(1)));
        shared.instruments = linked(&["AAPL", "005930"]);
        let items = Collected {
            news: Ok(vec![shared]),
            filings: Ok(Vec::new()),
        };
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &items,
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &all(),
        };
        let material =
            run(source.material(BriefingKind::ClosingReview, week(now()))).expect("자료");
        assert_eq!(material.evidence.len(), 1);
        assert_eq!(material.evidence[0].owner, Some(symbol("005930")));
    }

    #[test]
    fn debug_output_hides_the_ports() {
        let portfolios = Portfolios::new(BTreeMap::new());
        let market = rates(Ok(None));
        let overview_reads = FixedMarketToolReads::default();
        let source = HoldingsBriefingMaterial {
            portfolios: &portfolios,
            received: &Kept(None),
            collected: &collected(Vec::new()),
            rates: &market,
            overview: &overview_reads,
            calendars: &open_sessions(),
            accounts: &[],
        };
        assert_eq!(format!("{source:?}"), "HoldingsBriefingMaterial { .. }");
        let empty = run(source.material(BriefingKind::Morning, week(now()))).expect("빈 자료");
        assert_eq!(empty.holdings, Vec::new());
        assert_eq!(empty.evidence, Vec::new());
    }
}
