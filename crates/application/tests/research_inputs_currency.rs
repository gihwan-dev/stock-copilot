#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use application::{
        DataAvailability, FinancialFact, FinancialLine, FinancialSource, FinancialStatement,
        FinancialUnit, Fundamentals, FundamentalsReading, InformationError, MetricValue,
        read_annual_fundamentals,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, Currency, Nanosecond, OffsetSeconds, Symbol, Timestamp,
        UnixSeconds, UntrustedText,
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

    fn amount(text: &str) -> Amount {
        Amount::parse(&AmountInput::new(text)).expect("금액")
    }

    fn statement(
        symbol: &Symbol,
        period_end: CalendarDate,
        currency: Currency,
    ) -> FinancialStatement {
        let lines = [
            ("BS: 자산총계", "900"),
            ("BS: 자본총계", "500"),
            ("BS: 현금및현금성자산", "100"),
            ("IS: 매출액", "1000"),
            ("IS: 영업이익", "120"),
            ("IS: 당기순이익", "90"),
            ("CF: 영업활동현금흐름", "150"),
        ]
        .into_iter()
        .map(|(label, value)| {
            FinancialLine::new(
                UntrustedText::try_new(label).expect("계정"),
                FinancialFact::new(
                    MetricValue::new(amount(value)),
                    FinancialUnit::Currency(currency),
                    period_end,
                    FinancialSource::Dart,
                ),
            )
        })
        .collect();
        FinancialStatement::new(symbol.clone(), period_end, lines)
    }

    struct CurrencyScriptedFundamentals(BTreeMap<i32, Currency>);

    impl Fundamentals for CurrencyScriptedFundamentals {
        fn statements(
            &self,
            symbol: &Symbol,
            period_end: CalendarDate,
        ) -> impl Future<
            Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>,
        > + Send {
            let year = *period_end.year().as_i32();
            std::future::ready(Ok(match self.0.get(&year) {
                Some(currency) => {
                    DataAvailability::Available(vec![statement(symbol, period_end, *currency)])
                }
                None => DataAvailability::NoData,
            }))
        }

        fn share_count(
            &self,
            _symbol: &Symbol,
            period_end: CalendarDate,
        ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
        {
            std::future::ready(Ok(DataAvailability::Available(FinancialFact::new(
                MetricValue::new(amount("1000")),
                FinancialUnit::Count,
                period_end,
                FinancialSource::Dart,
            ))))
        }
    }

    #[test]
    fn read_annual_fundamentals_requires_matching_currency_between_latest_and_previous_year() {
        let symbol = Symbol::try_new("005930").expect("종목");

        let mismatched = CurrencyScriptedFundamentals(BTreeMap::from([
            (2025_i32, Currency::Krw),
            (2024_i32, Currency::Usd),
        ]));
        assert_eq!(
            block_on(read_annual_fundamentals(&mismatched, &symbol, now())),
            FundamentalsReading::NoData
        );

        let consistent_usd = CurrencyScriptedFundamentals(BTreeMap::from([
            (2025_i32, Currency::Usd),
            (2024_i32, Currency::Usd),
        ]));
        let FundamentalsReading::Ready(found) =
            block_on(read_annual_fundamentals(&consistent_usd, &symbol, now()))
        else {
            panic!("동일 USD 통화 연간 재무 기대");
        };
        assert_eq!(found.currency, Currency::Usd);
    }
}
