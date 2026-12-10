#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use application::{
        DataAvailability, ExplainedFundamentals, FinancialFact, FinancialLine, FinancialSource,
        FinancialStatement, FinancialUnit, Fundamentals, FundamentalsGap, FundamentalsOutage,
        FundamentalsReading, InformationError, MetricValue, ResetTime, ResponseMismatch,
        read_annual_fundamentals, read_annual_fundamentals_explained,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, Currency, Nanosecond, OffsetSeconds, StatementLayout,
        Symbol, Timestamp, UnixSeconds, UntrustedText,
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

    fn now() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_796_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    const GENERAL: &[&str] = &[
        "BS: 자산총계",
        "BS: 자본총계",
        "BS: 현금및현금성자산",
        "IS: 매출액",
        "IS: 영업이익",
        "IS: 당기순이익",
        "CF: 영업활동현금흐름",
    ];

    const BANK_WITHOUT_CASH_FLOW: &[&str] = &[
        "BS: 자산총계",
        "BS: 자본총계",
        "BS: 예수부채",
        "IS: 순이자이익",
        "IS: 당기순이익",
    ];

    const GENERAL_WITHOUT_CASH_FLOW: &[&str] = &[
        "BS: 자산총계",
        "BS: 자본총계",
        "IS: 매출액",
        "IS: 영업이익",
        "IS: 당기순이익",
    ];

    #[derive(Clone, Copy)]
    enum Statements {
        Lines(&'static [&'static str]),
        Missing,
        Fails(InformationError),
    }

    #[derive(Clone, Copy)]
    enum Shares {
        Counted,
        Missing,
    }

    struct Script {
        statements: Statements,
        shares: Shares,
    }

    fn won_line(label: &str, period_end: CalendarDate) -> FinancialLine {
        FinancialLine::new(
            UntrustedText::try_new(label).expect("계정"),
            FinancialFact::new(
                MetricValue::new(Amount::parse(&AmountInput::new("1000")).expect("금액")),
                FinancialUnit::Currency(Currency::Krw),
                period_end,
                FinancialSource::Dart,
            ),
        )
    }

    impl Fundamentals for Script {
        fn statements(
            &self,
            symbol: &Symbol,
            period_end: CalendarDate,
        ) -> impl Future<
            Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>,
        > + Send {
            let reply = match self.statements {
                Statements::Lines(labels) => {
                    let lines = labels
                        .iter()
                        .map(|label| won_line(label, period_end))
                        .collect();
                    Ok(DataAvailability::Available(vec![FinancialStatement::new(
                        symbol.clone(),
                        period_end,
                        lines,
                    )]))
                }
                Statements::Missing => Ok(DataAvailability::NoData),
                Statements::Fails(error) => Err(error),
            };
            std::future::ready(reply)
        }

        fn share_count(
            &self,
            _symbol: &Symbol,
            period_end: CalendarDate,
        ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
        {
            std::future::ready(Ok(match self.shares {
                Shares::Counted => DataAvailability::Available(FinancialFact::new(
                    MetricValue::new(Amount::parse(&AmountInput::new("100")).expect("주식수")),
                    FinancialUnit::Count,
                    period_end,
                    FinancialSource::Dart,
                )),
                Shares::Missing => DataAvailability::NoData,
            }))
        }
    }

    fn explain(statements: Statements, shares: Shares) -> ExplainedFundamentals {
        let symbol = Symbol::try_new("105560").expect("종목");
        block_on(read_annual_fundamentals_explained(
            &Script { statements, shares },
            &symbol,
            now(),
            None,
        ))
    }

    fn reading(statements: Statements, shares: Shares) -> FundamentalsReading {
        let symbol = Symbol::try_new("105560").expect("종목");
        block_on(read_annual_fundamentals(
            &Script { statements, shares },
            &symbol,
            now(),
        ))
    }

    #[test]
    fn a_bank_whose_core_accounts_do_not_map_is_told_apart_from_missing_filings() {
        assert_eq!(
            explain(Statements::Lines(BANK_WITHOUT_CASH_FLOW), Shares::Counted),
            ExplainedFundamentals::Missing(FundamentalsGap::CoreAccountsMissing(
                StatementLayout::Financial
            ))
        );
        assert_eq!(
            explain(
                Statements::Lines(GENERAL_WITHOUT_CASH_FLOW),
                Shares::Counted
            ),
            ExplainedFundamentals::Missing(FundamentalsGap::CoreAccountsMissing(
                StatementLayout::General
            ))
        );
        assert_eq!(
            explain(Statements::Missing, Shares::Counted),
            ExplainedFundamentals::Missing(FundamentalsGap::NoStatements)
        );
    }

    #[test]
    fn a_missing_share_count_is_its_own_gap_not_a_statement_problem() {
        assert_eq!(
            explain(Statements::Lines(GENERAL), Shares::Missing),
            ExplainedFundamentals::Missing(FundamentalsGap::NoShareCount)
        );
        assert_eq!(
            explain(Statements::Lines(BANK_WITHOUT_CASH_FLOW), Shares::Missing),
            ExplainedFundamentals::Missing(FundamentalsGap::CoreAccountsMissing(
                StatementLayout::Financial
            ))
        );
    }

    #[test]
    fn network_or_usage_limit_failures_are_transient_and_bad_replies_are_not() {
        assert_eq!(
            explain(
                Statements::Fails(InformationError::Unavailable(ResetTime::NotProvided)),
                Shares::Counted
            ),
            ExplainedFundamentals::Unavailable(FundamentalsOutage::Transient)
        );
        assert_eq!(
            explain(
                Statements::Fails(InformationError::InvalidResponse(ResponseMismatch::Schema)),
                Shares::Counted
            ),
            ExplainedFundamentals::Unavailable(FundamentalsOutage::Persistent)
        );
    }

    #[test]
    fn ready_statements_carry_their_layout_and_the_old_reading_is_unchanged() {
        let ExplainedFundamentals::Ready(found, layout) =
            explain(Statements::Lines(GENERAL), Shares::Counted)
        else {
            panic!("일반 기업 재무가 읽혀야 한다");
        };
        assert_eq!(layout, StatementLayout::General);
        assert_eq!(
            reading(Statements::Lines(GENERAL), Shares::Counted),
            FundamentalsReading::Ready(found)
        );
        for (statements, shares) in [
            (Statements::Lines(BANK_WITHOUT_CASH_FLOW), Shares::Counted),
            (Statements::Lines(GENERAL), Shares::Missing),
            (Statements::Missing, Shares::Counted),
        ] {
            assert_eq!(reading(statements, shares), FundamentalsReading::NoData);
        }
        assert_eq!(
            reading(
                Statements::Fails(InformationError::Unavailable(ResetTime::NotProvided)),
                Shares::Counted
            ),
            FundamentalsReading::Unavailable
        );
    }
}
