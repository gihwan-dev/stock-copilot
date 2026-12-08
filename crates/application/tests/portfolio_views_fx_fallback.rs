#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::future::{Future, ready};
    use std::sync::RwLock;
    use std::task::{Context, Poll, Waker};

    use application::{
        CacheWriteOutcome, FxRateQuery, GetAllocationView, GetPortfolioView, MarketDataRepository,
        PortfolioRepository, RetryDelay, StoredView, SystemFailure, SystemPort, SystemPortError,
        WriteCompleted,
    };
    use domain::{
        AccountId, AcquisitionPrice, BuyingPower, Candle, CandlePeriod, Currency, FxPair, FxRate,
        FxRateKind, FxSource, Holding, HoldingObservation, InstrumentId, KnownMarket, Money,
        Nanosecond, NumericInput, OffsetSeconds, Portfolio, PriceAdjustment, Quantity, Quote,
        Ratio, ReportedHolding, ResolvedOrderInstrument, Symbol, SyncOutcome, SyncRecord,
        TimeInterval, Timestamp, Total, TotalCompleteness, UnixSeconds,
    };

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut pinned = Box::pin(future);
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

    fn num(raw: &str) -> NumericInput {
        NumericInput::try_new(raw).expect("숫자")
    }

    fn money(raw: &str, currency: Currency) -> Money {
        Money::parse(&num(raw), currency).expect("금액")
    }

    fn fx(price: &str, pair: FxPair, kind: FxRateKind, start: i64, end: i64) -> FxRate {
        FxRate::parse(
            &num(price),
            pair,
            kind,
            TimeInterval::try_new(at(start), at(end)).expect("구간"),
            FxSource::TossOpenApi,
        )
        .expect("환율")
    }

    fn mixed_portfolio(observed_at: Timestamp) -> Portfolio {
        let kr_inst = ResolvedOrderInstrument::reported_by_broker(
            Symbol::try_new("005930").expect("국내"),
            KnownMarket::Kr,
        )
        .expect("국내 종목");
        let us_inst = ResolvedOrderInstrument::reported_by_broker(
            Symbol::try_new("AAPL").expect("미국"),
            KnownMarket::Us,
        )
        .expect("미국 종목");
        let kr_holding = Holding::new(
            kr_inst,
            Quantity::parse(&num("10")).expect("수량"),
            AcquisitionPrice::try_new(money("70000", Currency::Krw)).expect("매입가"),
            HoldingObservation::new(
                None,
                Some(
                    ReportedHolding::new(
                        money("700000", Currency::Krw),
                        money("0", Currency::Krw),
                        Ratio::parse(&num("0")).expect("수익률"),
                    )
                    .expect("보고"),
                ),
                observed_at,
            ),
        )
        .expect("국내 보유");
        let us_holding = Holding::new(
            us_inst,
            Quantity::parse(&num("2")).expect("수량"),
            AcquisitionPrice::try_new(money("100", Currency::Usd)).expect("매입가"),
            HoldingObservation::new(
                None,
                Some(
                    ReportedHolding::new(
                        money("200", Currency::Usd),
                        money("0", Currency::Usd),
                        Ratio::parse(&num("0")).expect("수익률"),
                    )
                    .expect("보고"),
                ),
                observed_at,
            ),
        )
        .expect("미국 보유");
        Portfolio::new(
            vec![kr_holding, us_holding],
            BuyingPower::new(money("100000", Currency::Krw), observed_at),
            BuyingPower::new(money("50", Currency::Usd), observed_at),
        )
        .expect("포트폴리오")
    }

    struct SinglePortfolioRepo(SyncRecord<Portfolio>);

    impl PortfolioRepository for SinglePortfolioRepo {
        fn record(
            &self,
            _account: &AccountId,
            _record: &SyncRecord<Portfolio>,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            ready(Ok(WriteCompleted))
        }

        fn latest(
            &self,
            _account: &AccountId,
        ) -> impl Future<Output = Result<Option<SyncRecord<Portfolio>>, SystemPortError>> + Send
        {
            ready(Ok(Some(self.0.clone())))
        }
    }

    struct ScriptedFxMarket {
        replies: RwLock<VecDeque<Result<Option<FxRate>, SystemPortError>>>,
        queries: RwLock<Vec<(FxPair, FxRateKind, FxRateQuery)>>,
    }

    impl ScriptedFxMarket {
        fn with_replies(replies: Vec<Result<Option<FxRate>, SystemPortError>>) -> Self {
            Self {
                replies: RwLock::new(replies.into()),
                queries: RwLock::new(Vec::new()),
            }
        }

        fn queries(&self) -> Vec<(FxPair, FxRateKind, FxRateQuery)> {
            self.queries.read().expect("lock").clone()
        }
    }

    impl MarketDataRepository for ScriptedFxMarket {
        fn store_quote(
            &self,
            _instrument: &InstrumentId,
            _quote: &Quote,
        ) -> impl Future<Output = Result<CacheWriteOutcome, SystemPortError>> + Send {
            ready(Ok(CacheWriteOutcome::Changed))
        }

        fn quote(
            &self,
            _instrument: &InstrumentId,
        ) -> impl Future<Output = Result<Option<Quote>, SystemPortError>> + Send {
            ready(Ok(None))
        }

        fn store_candles(
            &self,
            _instrument: &InstrumentId,
            _candles: &[Candle],
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            ready(Ok(WriteCompleted))
        }

        fn candles(
            &self,
            _instrument: &InstrumentId,
            _window: TimeInterval,
            _period: CandlePeriod,
            _adjustment: PriceAdjustment,
        ) -> impl Future<Output = Result<Vec<Candle>, SystemPortError>> + Send {
            ready(Ok(Vec::new()))
        }

        fn store_fx_rate(
            &self,
            _rate: &FxRate,
        ) -> impl Future<Output = Result<CacheWriteOutcome, SystemPortError>> + Send {
            ready(Ok(CacheWriteOutcome::Changed))
        }

        fn fx_rate(
            &self,
            pair: FxPair,
            kind: FxRateKind,
            at: FxRateQuery,
        ) -> impl Future<Output = Result<Option<FxRate>, SystemPortError>> + Send {
            self.queries.write().expect("lock").push((pair, kind, at));
            let reply = self
                .replies
                .write()
                .expect("lock")
                .pop_front()
                .unwrap_or(Ok(None));
            ready(reply)
        }
    }

    fn assert_allocation_uses_fallback(
        portfolios: &SinglePortfolioRepo,
        market: &ScriptedFxMarket,
        account: &AccountId,
    ) {
        let allocation = block_on(
            GetAllocationView::new(portfolios, market)
                .allowing_last_known_fx()
                .execute(account),
        )
        .expect("배분 조회");
        let StoredView::Recorded(alloc_view) = allocation else {
            panic!("기록 필요");
        };
        let SyncOutcome::Complete(alloc) = alloc_view.outcome() else {
            panic!("완료 필요");
        };
        assert!(alloc.holdings().instruments().is_ok());
    }

    #[test]
    fn allowing_last_known_fx_uses_expired_rate_while_default_stays_strict() {
        let account = AccountId::new(7);
        let recorded_at = at(500);
        let expired_rate = fx("1400", FxPair::UsdKrw, FxRateKind::Mid, 100, 200);
        let portfolios = SinglePortfolioRepo(SyncRecord::new(
            recorded_at,
            SyncOutcome::Complete(mixed_portfolio(recorded_at)),
        ));
        let market = ScriptedFxMarket::with_replies(vec![
            Ok(Some(expired_rate)),
            Ok(Some(expired_rate)),
            Ok(Some(expired_rate)),
        ]);

        let strict = block_on(GetPortfolioView::new(&portfolios, &market).execute(&account))
            .expect("엄격 조회");
        let StoredView::Recorded(strict_view) = strict else {
            panic!("기록 필요");
        };
        let SyncOutcome::Complete(strict_val) = strict_view.outcome() else {
            panic!("완료 필요");
        };
        assert_eq!(
            strict_val.assets().completeness(),
            TotalCompleteness::Incomplete
        );

        let relaxed = block_on(
            GetPortfolioView::new(&portfolios, &market)
                .allowing_last_known_fx()
                .execute(&account),
        )
        .expect("폴백 조회");
        let StoredView::Recorded(relaxed_view) = relaxed else {
            panic!("기록 필요");
        };
        assert_eq!(relaxed_view.exchange_rate_lookup(), &Ok(Some(expired_rate)));
        let SyncOutcome::Complete(relaxed_val) = relaxed_view.outcome() else {
            panic!("완료 필요");
        };
        let Total::Complete(total) = relaxed_val.assets() else {
            panic!("완전 합계 필요");
        };
        let (total_money, used_rates, _) = total.value().clone().into_parts();
        assert_eq!(total_money.amount().as_decimal().to_string(), "1150000");
        assert_eq!(used_rates, vec![expired_rate]);
        assert_allocation_uses_fallback(&portfolios, &market, &account);
    }

    #[test]
    fn allowing_last_known_fx_falls_back_once_to_latest_when_at_is_none_and_propagates_errors() {
        let account = AccountId::new(8);
        let recorded_at = at(100);
        let latest_rate = fx("1350", FxPair::UsdKrw, FxRateKind::Mid, 200, 300);
        let portfolios = SinglePortfolioRepo(SyncRecord::new(
            recorded_at,
            SyncOutcome::Complete(mixed_portfolio(recorded_at)),
        ));
        let market = ScriptedFxMarket::with_replies(vec![Ok(None), Ok(Some(latest_rate))]);

        let fallback = block_on(
            GetPortfolioView::new(&portfolios, &market)
                .allowing_last_known_fx()
                .execute(&account),
        )
        .expect("최근 폴백 조회");
        let StoredView::Recorded(view) = fallback else {
            panic!("기록 필요");
        };
        assert_eq!(view.exchange_rate_lookup(), &Ok(Some(latest_rate)));
        let SyncOutcome::Complete(val) = view.outcome() else {
            panic!("완료 필요");
        };
        assert_eq!(val.assets().completeness(), TotalCompleteness::Complete);
        assert_eq!(
            market.queries(),
            vec![
                (
                    FxPair::UsdKrw,
                    FxRateKind::Mid,
                    FxRateQuery::At(recorded_at)
                ),
                (FxPair::UsdKrw, FxRateKind::Mid, FxRateQuery::Latest),
            ]
        );

        let err = SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData);
        let error_market = ScriptedFxMarket::with_replies(vec![Err(err)]);
        let failed = block_on(
            GetPortfolioView::new(&portfolios, &error_market)
                .allowing_last_known_fx()
                .execute(&account),
        )
        .expect("오류 보존 조회");
        let StoredView::Recorded(failed_view) = failed else {
            panic!("기록 필요");
        };
        assert_eq!(failed_view.exchange_rate_lookup(), &Err(err));
        assert_eq!(error_market.queries().len(), 1);
    }

    fn assert_relaxed_completeness(
        portfolios: &SinglePortfolioRepo,
        account: &AccountId,
        replies: Vec<Result<Option<FxRate>, SystemPortError>>,
        expected: TotalCompleteness,
        expected_queries: usize,
    ) {
        let market = ScriptedFxMarket::with_replies(replies);
        let StoredView::Recorded(view) = block_on(
            GetPortfolioView::new(portfolios, &market)
                .allowing_last_known_fx()
                .execute(account),
        )
        .expect("조회") else {
            panic!("기록 필요");
        };
        let SyncOutcome::Complete(val) = view.outcome() else {
            panic!("완료 필요");
        };
        assert_eq!(val.assets().completeness(), expected);
        assert_eq!(market.queries().len(), expected_queries);
    }

    #[test]
    fn allowing_last_known_fx_accepts_exact_as_of_and_rejects_future_or_mismatched_rates() {
        let account = AccountId::new(9);
        let recorded_at = at(200);
        let portfolios = SinglePortfolioRepo(SyncRecord::new(
            recorded_at,
            SyncOutcome::Complete(mixed_portfolio(recorded_at)),
        ));

        let exact_as_of = fx("1400", FxPair::UsdKrw, FxRateKind::Mid, 200, 250);
        let future_rate = fx("1400", FxPair::UsdKrw, FxRateKind::Mid, 201, 300);
        let wrong_pair = fx("1400", FxPair::KrwUsd, FxRateKind::Mid, 100, 150);
        let wrong_kind = fx("1400", FxPair::UsdKrw, FxRateKind::Buy, 100, 150);

        assert_relaxed_completeness(
            &portfolios,
            &account,
            vec![Ok(Some(exact_as_of))],
            TotalCompleteness::Complete,
            1_usize,
        );
        for rejected in [future_rate, wrong_pair, wrong_kind] {
            assert_relaxed_completeness(
                &portfolios,
                &account,
                vec![Ok(Some(rejected))],
                TotalCompleteness::Incomplete,
                1_usize,
            );
        }
        for rejected_latest in [wrong_pair, wrong_kind] {
            assert_relaxed_completeness(
                &portfolios,
                &account,
                vec![Ok(None), Ok(Some(rejected_latest))],
                TotalCompleteness::Incomplete,
                2_usize,
            );
        }
    }

    #[test]
    fn latest_fallback_error_propagates_and_strict_mode_never_queries_latest() {
        let account = AccountId::new(10);
        let recorded_at = at(200);
        let portfolios = SinglePortfolioRepo(SyncRecord::new(
            recorded_at,
            SyncOutcome::Complete(mixed_portfolio(recorded_at)),
        ));
        let exact_as_of = fx("1400", FxPair::UsdKrw, FxRateKind::Mid, 200, 250);
        let err = SystemPortError::new(
            SystemPort::Repository,
            SystemFailure::Unavailable(RetryDelay::Unknown),
        );

        let latest_err_market = ScriptedFxMarket::with_replies(vec![Ok(None), Err(err)]);
        let StoredView::Recorded(latest_err_view) = block_on(
            GetPortfolioView::new(&portfolios, &latest_err_market)
                .allowing_last_known_fx()
                .execute(&account),
        )
        .expect("최근 오류 전파") else {
            panic!("기록 필요");
        };
        assert_eq!(latest_err_view.exchange_rate_lookup(), &Err(err));
        let SyncOutcome::Complete(latest_err_val) = latest_err_view.outcome() else {
            panic!("완료 필요");
        };
        assert_eq!(
            latest_err_val.assets().completeness(),
            TotalCompleteness::Incomplete
        );
        assert_eq!(latest_err_market.queries().len(), 2_usize);

        let strict_market = ScriptedFxMarket::with_replies(vec![Ok(None), Ok(Some(exact_as_of))]);
        let StoredView::Recorded(strict_view) =
            block_on(GetPortfolioView::new(&portfolios, &strict_market).execute(&account))
                .expect("엄격 미폴백")
        else {
            panic!("기록 필요");
        };
        assert_eq!(strict_view.exchange_rate_lookup(), &Ok(None));
        assert_eq!(strict_market.queries().len(), 1_usize);

        let strict_alloc_market =
            ScriptedFxMarket::with_replies(vec![Ok(None), Ok(Some(exact_as_of))]);
        let StoredView::Recorded(strict_alloc_view) =
            block_on(GetAllocationView::new(&portfolios, &strict_alloc_market).execute(&account))
                .expect("배분 엄격 미폴백")
        else {
            panic!("기록 필요");
        };
        assert_eq!(strict_alloc_view.exchange_rate_lookup(), &Ok(None));
        assert_eq!(strict_alloc_market.queries().len(), 1_usize);
    }
}
