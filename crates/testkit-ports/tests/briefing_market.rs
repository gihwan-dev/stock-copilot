#[cfg(test)]
mod tests {
    use application::{
        BriefingMaterialSource, CollectedItemHandle, CollectedItemReads, CollectedKind,
        HoldingsBriefingMaterial, MarketFigures, MarketToolError, ObservedCollectedItem,
        PortfolioRepository, ReceivedPortfolios, SystemPortError, WriteCompleted,
    };
    use application::{
        MarketOverviewToolView, OverviewItem, OverviewToolLine, OverviewUnit, SessionStatus,
        SessionToolLine, ValueProvenance, market_briefing_facts,
    };
    use domain::{
        BriefingKind, KnownMarket, Nanosecond, NumericInput, OffsetSeconds, Ratio, Timestamp,
        UnixSeconds, UntrustedText,
    };
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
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

    fn at() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_795_995_600),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    fn ratio(text: &str) -> Ratio {
        Ratio::parse(&NumericInput::try_new(text).expect("입력")).expect("비율")
    }

    fn line(item: OverviewItem, unit: OverviewUnit, value: &str, change: &str) -> OverviewToolLine {
        OverviewToolLine {
            item,
            unit,
            value: ratio(value),
            change_rate: Some(ratio(change)),
            provenance: match item {
                OverviewItem::Sp500 | OverviewItem::Nasdaq100 => ValueProvenance::Approximate,
                OverviewItem::Kospi
                | OverviewItem::Kosdaq
                | OverviewItem::KrBond3Y
                | OverviewItem::KrBond10Y
                | OverviewItem::UsdKrw
                | OverviewItem::UsTreasury2Y
                | OverviewItem::UsTreasury10Y
                | OverviewItem::CrudeOil
                | OverviewItem::Gold
                | OverviewItem::DollarIndex => ValueProvenance::Official,
            },
            collected_at: at(),
        }
    }

    fn overview() -> MarketOverviewToolView {
        MarketOverviewToolView {
            lines: vec![
                line(
                    OverviewItem::Kospi,
                    OverviewUnit::IndexPoints,
                    "2650.3",
                    "0.0112",
                ),
                line(
                    OverviewItem::KrBond3Y,
                    OverviewUnit::YieldPercent,
                    "2.81",
                    "-0.004",
                ),
                line(OverviewItem::UsdKrw, OverviewUnit::KrwPerUsd, "1385.2", "0"),
                line(
                    OverviewItem::Sp500,
                    OverviewUnit::UsdPrice,
                    "598.4",
                    "-0.0031",
                ),
            ],
            sessions: vec![
                SessionToolLine {
                    market: KnownMarket::Kr,
                    status: SessionStatus::Holiday,
                    collected_at: at(),
                },
                SessionToolLine {
                    market: KnownMarket::Us,
                    status: SessionStatus::Closed,
                    collected_at: at(),
                },
            ],
        }
    }

    fn texts(facts: &[UntrustedText]) -> Vec<&str> {
        facts.iter().map(UntrustedText::as_untrusted_str).collect()
    }

    #[test]
    fn morning_facts_quote_every_market_line_with_units_signs_and_the_etf_marker() {
        let facts = market_briefing_facts(BriefingKind::Morning, &overview());
        assert_eq!(
            texts(&facts),
            vec![
                "시장: 코스피 2650.30 (+1.12%)",
                "시장: 국고채 3년 2.81% (-0.40%)",
                "시장: 원/달러 1385.20원 (0.00%)",
                "시장: 미국 S&P500 $598.40 (-0.31%) [ETF 근사값]",
                "오늘 일정: 한국장 휴장",
                "오늘 일정: 미국장 장 마감",
            ]
        );
    }

    #[test]
    fn pre_us_facts_keep_only_us_lines_and_the_us_session() {
        let facts = market_briefing_facts(BriefingKind::PreUsMarket, &overview());
        assert_eq!(
            texts(&facts),
            vec![
                "시장: 원/달러 1385.20원 (0.00%)",
                "시장: 미국 S&P500 $598.40 (-0.31%) [ETF 근사값]",
                "오늘 일정: 미국장 장 마감",
            ]
        );
        assert_eq!(
            market_briefing_facts(BriefingKind::ClosingReview, &overview()),
            Vec::new()
        );
    }

    struct Inner;

    impl PortfolioRepository for Inner {
        fn record(
            &self,
            _account: &domain::AccountId,
            _record: &domain::SyncRecord<domain::Portfolio>,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Ok(WriteCompleted))
        }

        fn latest(
            &self,
            _account: &domain::AccountId,
        ) -> impl Future<
            Output = Result<Option<domain::SyncRecord<domain::Portfolio>>, SystemPortError>,
        > + Send {
            std::future::ready(Ok(None))
        }
    }

    impl ReceivedPortfolios for Inner {
        fn latest_received(
            &self,
            _account: &domain::AccountId,
        ) -> impl Future<
            Output = Result<Option<domain::SyncRecord<domain::Portfolio>>, SystemPortError>,
        > + Send {
            std::future::ready(Ok(None))
        }
    }

    impl CollectedItemReads for Inner {
        fn collected_since(
            &self,
            _kind: CollectedKind,
            _since: Timestamp,
        ) -> impl Future<Output = Result<Vec<ObservedCollectedItem>, SystemPortError>> + Send
        {
            std::future::ready(Ok(Vec::new()))
        }

        fn collected_item(
            &self,
            _handle: &CollectedItemHandle,
        ) -> impl Future<Output = Result<Option<ObservedCollectedItem>, SystemPortError>> + Send
        {
            std::future::ready(Ok(None))
        }
    }

    fn market_figures(kind: BriefingKind, market: &FixedMarketToolReads) -> MarketFigures {
        let rates = testkit_ports::memory::MemoryMarketDataRepository::default();
        for _ in 0_u8..3_u8 {
            rates
                .script_fx_rate()
                .push(testkit_ports::memory::MemoryReply::Return(Ok(None)));
        }
        let calendars = testkit_ports::scripted::ScriptedMarketInfo::default();
        for _ in 0_u8..2_u8 {
            calendars
                .script_calendar()
                .push(Err(application::PortError::new(
                    application::ReadEndpoint::Instruments,
                    application::HttpStatus::NotReceived,
                    application::PortErrorKind::Unavailable {
                        cause: application::UnavailableCause::Network,
                        retry: application::RetryDelay::Unknown,
                    },
                )));
        }
        let source = HoldingsBriefingMaterial {
            portfolios: &Inner,
            received: &Inner,
            collected: &Inner,
            rates: &rates,
            overview: market,
            calendars: &calendars,
            accounts: &[],
        };
        run(source.material(kind, domain::briefing_window(None, at())))
            .expect("자료")
            .market
    }

    #[test]
    fn closing_review_keeps_the_holdings_context_without_fetching_market_data() {
        let market = FixedMarketToolReads::default().with_overview(Ok(Some(overview())));
        assert_eq!(
            market_figures(BriefingKind::ClosingReview, &market),
            MarketFigures::NotIncluded
        );
        assert_eq!(market.calls(), []);
    }

    #[test]
    fn the_wrapper_appends_market_facts_and_stays_silent_when_reads_fail() {
        let connected = FixedMarketToolReads::default().with_overview(Ok(Some(overview())));
        assert_eq!(
            market_figures(BriefingKind::Morning, &connected),
            MarketFigures::Listed(market_briefing_facts(BriefingKind::Morning, &overview()))
        );
        assert_eq!(
            market_briefing_facts(BriefingKind::Morning, &overview()).len(),
            6
        );
        let failing = FixedMarketToolReads::default().failing_with(MarketToolError::NotConnected);
        assert_eq!(
            market_figures(BriefingKind::Morning, &failing),
            MarketFigures::Unavailable
        );
    }
}
