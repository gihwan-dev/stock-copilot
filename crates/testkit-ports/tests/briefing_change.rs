#[cfg(test)]
mod tests {
    use application::{
        AiEvent, BriefingContextSource, BriefingOutcome, BriefingRecord, BriefingRepository,
        EventBus, HoldingsBriefingContext, IsolationCheck, NewsRepository, PortfolioRepository,
        RunBriefing, RunInput, SystemFailure, SystemPort, SystemPortError, WriteCompleted,
    };
    use domain::{
        AccountId, AcquisitionPrice, BriefingId, BriefingKind, BuyingPower, CommonShare, Currency,
        CurrencyAmounts, DailyProfitLoss, DisplayInstrumentName, Holding, HoldingObservation,
        InstrumentId, KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode,
        MasterInstrument, MasterInstrumentRow, MasterSecurityType, Money, Nanosecond, NewsItem,
        NumericInput, NxtTrading, OffsetSeconds, Portfolio, PortfolioDailyProfitLoss, Quantity,
        Ratio, ReportedHolding, ReportedPortfolio, Symbol, SyncOutcome, SyncRecord, Timestamp,
        TradingSuspension, UnixSeconds, UntrustedText,
    };
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    use testkit_ports::SteppedClock;
    use testkit_ports::chat_fakes::{AiProviderCall, ScriptedAiEventStream, ScriptedAiProvider};

    const KST_0840: i64 = 1_795_995_600;
    const KST_MIDNIGHT: i64 = KST_0840 - 31_200;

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
        at(KST_0840)
    }

    fn money(value: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(value).expect("입력"), currency).expect("금액")
    }

    fn ratio(value: &str) -> Ratio {
        Ratio::parse(&NumericInput::try_new(value).expect("입력")).expect("비율")
    }

    struct Daily<'a> {
        amount: &'a str,
        rate: &'a str,
    }

    fn holding(
        symbol: &str,
        currency: Currency,
        name: Option<&str>,
        daily: Option<&Daily<'_>>,
    ) -> Holding {
        let master = MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new(match currency {
                Currency::Krw => "KOSPI",
                Currency::Usd => "NASDAQ",
            })
            .expect("시장"),
            instrument_id: InstrumentId::try_new(symbol).expect("ID"),
            symbol: Symbol::try_new(symbol).expect("심볼"),
            name: DisplayInstrumentName::try_new("마스터 이름").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("종류"),
            ),
            currency,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: match currency {
                Currency::Krw => Some(KoreanMasterDetail {
                    liquidation: LiquidationTrading::Regular,
                    krx: TradingSuspension::Clear,
                    nxt: NxtTrading::Unsupported,
                }),
                Currency::Usd => None,
            },
            observed_at: now(),
        })
        .expect("마스터");
        let reported = daily.map(|value| {
            ReportedHolding::new(
                money("1000", currency),
                money("10", currency),
                ratio("0.01"),
            )
            .expect("보고")
            .with_daily_profit_loss(DailyProfitLoss::new(
                money(value.amount, currency),
                ratio(value.rate),
            ))
            .expect("일간")
        });
        let held = Holding::new(
            master.order_instrument().expect("종목"),
            Quantity::parse(&NumericInput::try_new("3").expect("수량 입력")).expect("수량"),
            AcquisitionPrice::try_new(money("11", currency)).expect("원가"),
            HoldingObservation::new(None, reported, now()),
        )
        .expect("보유");
        match name {
            Some(value) => {
                held.with_reported_name(DisplayInstrumentName::try_new(value).expect("이름"))
            }
            None => held,
        }
    }

    fn portfolio(holdings: Vec<Holding>) -> Portfolio {
        Portfolio::new(
            holdings,
            BuyingPower::new(money("1", Currency::Krw), now()),
            BuyingPower::new(money("1", Currency::Usd), now()),
        )
        .expect("포트폴리오")
    }

    fn summary(krw: &str, usd: Option<&str>, rate: &str) -> ReportedPortfolio {
        let zero = CurrencyAmounts::new(money("0", Currency::Krw), None).expect("금액");
        ReportedPortfolio::new(zero, zero, zero, now()).with_daily_profit_loss(
            PortfolioDailyProfitLoss::new(
                CurrencyAmounts::new(
                    money(krw, Currency::Krw),
                    usd.map(|value| money(value, Currency::Usd)),
                )
                .expect("일간 금액"),
                ratio(rate),
            ),
        )
    }

    fn mixed() -> Portfolio {
        portfolio(vec![
            holding(
                "005930",
                Currency::Krw,
                Some("삼성전자"),
                Some(&Daily {
                    amount: "-12000",
                    rate: "-0.012",
                }),
            ),
            holding(
                "AAPL",
                Currency::Usd,
                None,
                Some(&Daily {
                    amount: "3.5",
                    rate: "0.0205",
                }),
            ),
        ])
        .with_reported(summary("-8000", Some("3.5"), "-0.0031"))
    }

    #[derive(Default)]
    struct Portfolios {
        records: BTreeMap<AccountId, SyncRecord<Portfolio>>,
        failure: Option<SystemPortError>,
    }

    impl Portfolios {
        fn one(recorded_at: Timestamp, outcome: SyncOutcome<Portfolio>) -> Self {
            let mut records = BTreeMap::new();
            let _saved = records.insert(AccountId::new(1), SyncRecord::new(recorded_at, outcome));
            Self {
                records,
                failure: None,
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
            std::future::ready(
                self.failure
                    .map_or_else(|| Ok(self.records.get(account).cloned()), Err),
            )
        }
    }

    struct NoNews;

    impl NewsRepository for NoNews {
        fn store(
            &self,
            _item: &NewsItem,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Ok(WriteCompleted))
        }
        fn for_instrument(
            &self,
            _instrument: &InstrumentId,
        ) -> impl Future<Output = Result<Vec<NewsItem>, SystemPortError>> + Send {
            std::future::ready(Ok(Vec::new()))
        }
    }

    fn facts_for(
        portfolios: &Portfolios,
        accounts: &[AccountId],
        kind: BriefingKind,
    ) -> Vec<String> {
        run(HoldingsBriefingContext {
            portfolios,
            news: &NoNews,
            accounts,
        }
        .context(kind, now()))
        .expect("문맥")
        .code_facts
        .iter()
        .map(|fact| fact.as_untrusted_str().to_owned())
        .collect()
    }

    fn closing(portfolios: &Portfolios) -> Vec<String> {
        facts_for(
            portfolios,
            &[AccountId::new(1)],
            BriefingKind::ClosingReview,
        )
    }

    const TOTAL: &str = "오늘 손익(토스증권 집계, 통화별 합산이며 서로 더하지 않는다): 원화 -8000원, 달러 종목 +3.50달러, 전체 손익률 -0.31% (원화 환산 기준)";
    const SAMSUNG: &str = "종목 삼성전자(005930): 오늘 손익 -12000원 (-1.20%)";
    const APPLE: &str = "종목 AAPL: 오늘 손익 +3.50달러 (+2.05%)";
    const NEVER: &str = "변동 분해 없음: 계좌 정보를 아직 한 번도 받지 못했다. 사용자가 할 일: 설정의 상태 화면에서 '보유 종목과 잔고'를 지금 업데이트한 뒤 '장 마감 리뷰'를 지금 업데이트한다.";
    const NOT_TODAY: &str = "변동 분해 없음: 오늘 받은 계좌 정보가 없다. 마지막으로 받은 것은 오늘 이전이다. 사용자가 할 일: 설정의 상태 화면에서 '보유 종목과 잔고'를 지금 업데이트한 뒤 '장 마감 리뷰'를 지금 업데이트한다.";

    #[test]
    fn closing_review_receives_todays_total_and_each_holding_ordered_by_move_size() {
        let portfolios = Portfolios::one(now(), SyncOutcome::Complete(mixed()));
        assert_eq!(closing(&portfolios), vec![TOTAL, APPLE, SAMSUNG]);
    }

    #[test]
    fn other_briefings_keep_their_code_facts_empty() {
        let portfolios = Portfolios::one(now(), SyncOutcome::Complete(mixed()));
        for kind in [BriefingKind::Morning, BriefingKind::PreUsMarket] {
            assert_eq!(
                facts_for(&portfolios, &[AccountId::new(1)], kind),
                Vec::<String>::new()
            );
        }
    }

    #[test]
    fn every_missing_data_case_names_its_reason_and_what_the_user_can_do() {
        assert_eq!(
            facts_for(&Portfolios::default(), &[], BriefingKind::ClosingReview),
            vec![
                "변동 분해 없음: 연결된 계좌가 없다. 사용자가 할 일: 설정에서 토스증권 계좌를 연결한다."
            ]
        );
        assert_eq!(closing(&Portfolios::default()), vec![NEVER]);
        assert_eq!(
            closing(&Portfolios::one(now(), SyncOutcome::Failed)),
            vec![
                "변동 분해 없음: 마지막으로 계좌 정보를 받으려던 시도가 실패했다. 사용자가 할 일: 네트워크를 확인하고 설정의 상태 화면에서 '보유 종목과 잔고'를 지금 업데이트한 뒤 '장 마감 리뷰'를 지금 업데이트한다."
            ]
        );
        assert_eq!(
            closing(&Portfolios::one(now(), SyncOutcome::AccessBlocked)),
            vec![
                "변동 분해 없음: 토스증권이 계좌 조회를 거절했다. 사용자가 할 일: 설정에서 토스증권 연결 상태를 확인한다."
            ]
        );
        assert_eq!(
            closing(&Portfolios::one(
                now(),
                SyncOutcome::Complete(portfolio(Vec::new()))
            )),
            vec![
                "변동 분해 없음: 보유 종목이 없다. 사용자가 할 일: 따로 할 일은 없다. 종목을 보유한 뒤에 오늘 손익이 나온다."
            ]
        );
        let unreported = portfolio(vec![holding("AAPL", Currency::Usd, None, None)]);
        assert_eq!(
            closing(&Portfolios::one(now(), SyncOutcome::Complete(unreported))),
            vec![
                "변동 분해 없음: 토스증권이 오늘 손익 수치를 주지 않았다. 사용자가 할 일: 잠시 뒤 설정의 상태 화면에서 '보유 종목과 잔고'를 지금 업데이트한 뒤 '장 마감 리뷰'를 지금 업데이트한다."
            ]
        );
    }

    #[test]
    fn account_data_from_before_today_in_korea_is_not_quoted_as_todays_change() {
        let before = Portfolios::one(at(KST_MIDNIGHT - 1), SyncOutcome::Complete(mixed()));
        assert_eq!(closing(&before), vec![NOT_TODAY]);
        let first_second = Portfolios::one(at(KST_MIDNIGHT), SyncOutcome::Complete(mixed()));
        assert_eq!(closing(&first_second), vec![TOTAL, APPLE, SAMSUNG]);
    }

    #[test]
    fn partial_account_data_is_quoted_with_a_warning() {
        let portfolios = Portfolios::one(now(), SyncOutcome::Partial(mixed()));
        assert_eq!(
            closing(&portfolios),
            vec![
                TOTAL,
                APPLE,
                SAMSUNG,
                "주의: 계좌 정보를 일부만 받아 빠진 종목이나 수치가 있을 수 있다."
            ]
        );
    }

    #[test]
    fn zero_and_missing_values_have_no_sign_and_no_empty_parts() {
        let flat = portfolio(vec![
            holding(
                "005930",
                Currency::Krw,
                None,
                Some(&Daily {
                    amount: "0",
                    rate: "0",
                }),
            ),
            holding("000660", Currency::Krw, None, None),
        ])
        .with_reported(summary("0", None, "0"));
        assert_eq!(
            closing(&Portfolios::one(now(), SyncOutcome::Complete(flat))),
            vec![
                "오늘 손익(토스증권 집계, 통화별 합산이며 서로 더하지 않는다): 원화 0원, 전체 손익률 0.00% (원화 환산 기준)",
                "종목 005930: 오늘 손익 0원 (0.00%)"
            ]
        );
    }

    #[test]
    fn only_the_twenty_largest_moves_are_listed_whichever_direction() {
        let holdings = (1_u32..=22_u32)
            .map(|index| {
                let rate = if index % 2 == 0 {
                    format!("0.{index:03}")
                } else {
                    format!("-0.{index:03}")
                };
                holding(
                    &format!("{index:06}"),
                    Currency::Krw,
                    None,
                    Some(&Daily {
                        amount: "1",
                        rate: &rate,
                    }),
                )
            })
            .collect();
        let many = portfolio(holdings).with_reported(summary("22", None, "0.01"));
        let facts = closing(&Portfolios::one(now(), SyncOutcome::Complete(many)));
        assert_eq!(facts.len(), 21);
        assert_eq!(facts[1], "종목 000022: 오늘 손익 +1원 (+2.20%)");
        assert_eq!(facts[2], "종목 000021: 오늘 손익 +1원 (-2.10%)");
        assert_eq!(facts[20], "종목 000003: 오늘 손익 +1원 (-0.30%)");
    }

    #[test]
    fn several_accounts_are_labelled_and_one_missing_account_does_not_hide_the_other() {
        let mut portfolios = Portfolios::one(now(), SyncOutcome::Complete(mixed()));
        let _stale = portfolios.records.insert(
            AccountId::new(2),
            SyncRecord::new(at(KST_MIDNIGHT - 86_400), SyncOutcome::Complete(mixed())),
        );
        let accounts = [AccountId::new(1), AccountId::new(2), AccountId::new(3)];
        assert_eq!(
            facts_for(&portfolios, &accounts, BriefingKind::ClosingReview),
            vec![
                format!("계좌 1: {TOTAL}"),
                format!("계좌 1: {APPLE}"),
                format!("계좌 1: {SAMSUNG}"),
                format!("계좌 2: {NOT_TODAY}"),
                format!("계좌 3: {NEVER}"),
            ]
        );
    }

    #[test]
    fn a_storage_failure_is_an_error_not_an_empty_list() {
        let failure = SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData);
        let portfolios = Portfolios {
            records: BTreeMap::new(),
            failure: Some(failure),
        };
        assert_eq!(
            run(HoldingsBriefingContext {
                portfolios: &portfolios,
                news: &NoNews,
                accounts: &[AccountId::new(1)],
            }
            .context(BriefingKind::ClosingReview, now())),
            Err(failure)
        );
    }

    struct Discard;

    impl BriefingRepository for Discard {
        fn save(
            &self,
            _record: &BriefingRecord,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Ok(WriteCompleted))
        }
        fn find(
            &self,
            _id: &BriefingId,
        ) -> impl Future<Output = Result<Option<BriefingRecord>, SystemPortError>> + Send {
            std::future::ready(Ok(None))
        }
        fn recent(
            &self,
        ) -> impl Future<Output = Result<Vec<BriefingRecord>, SystemPortError>> + Send {
            std::future::ready(Ok(Vec::new()))
        }
    }

    fn closing_prompt(portfolios: &Portfolios) -> String {
        let provider = ScriptedAiProvider::default();
        provider
            .script_run()
            .push(Ok(ScriptedAiEventStream::from_events(vec![
                AiEvent::IsolationChecked(IsolationCheck::Passed),
                AiEvent::TextDelta(UntrustedText::try_new("리뷰").expect("글")),
            ])));
        let context = HoldingsBriefingContext {
            portfolios,
            news: &NoNews,
            accounts: &[AccountId::new(1)],
        };
        let report = run(RunBriefing {
            ai: &provider,
            repository: &Discard,
            context: &context,
            clock: &SteppedClock::new(now()),
            events: &EventBus::default(),
        }
        .execute(BriefingKind::ClosingReview))
        .expect("마감 리뷰");
        match report.record.outcome {
            BriefingOutcome::Completed { .. } => {}
            BriefingOutcome::Failed(failure) => panic!("실패: {failure:?}"),
        }
        let calls = provider.calls();
        let [AiProviderCall::Run(spec)] = calls.as_slice() else {
            panic!("분석 한 번이 아님: {calls:?}");
        };
        let RunInput::Analysis(analysis) = spec.input() else {
            panic!("분석 입력이 아님");
        };
        analysis.as_str().to_owned()
    }

    #[test]
    fn the_closing_review_prompt_carries_the_numbers_inside_code_facts() {
        let prompt = closing_prompt(&Portfolios::one(now(), SyncOutcome::Complete(mixed())));
        assert!(prompt.contains(&format!(
            "<code_facts>\n{TOTAL}\n{APPLE}\n{SAMSUNG}\n</code_facts>"
        )));
    }

    #[test]
    fn the_closing_review_prompt_never_has_an_empty_code_facts_block() {
        let prompt = closing_prompt(&Portfolios::default());
        assert!(prompt.contains(&format!("<code_facts>\n{NEVER}\n</code_facts>")));
        assert!(prompt.contains("\"변동 분해 없음\"으로 시작하는 줄이 있으면"));
        assert!(prompt.contains("이유와 사용자가 할 일을"));
    }
}
