#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use application::{
        DataAvailability, FinancialFact, FinancialLine, FinancialSource, FinancialStatement,
        FinancialUnit, Fundamentals, FundamentalsReading, InformationError, MacroFact,
        MacroFactorKind, MacroFactorReading, MacroObservation, MacroSeries, MacroSeriesId,
        MacroSource, MacroUnit, MetricValue, read_annual_fundamentals, read_macro_factors,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, Currency, DayNumber, MonthNumber,
        Nanosecond, OffsetSeconds, Symbol, Timestamp, UnixSeconds, UntrustedText,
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

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn amount(text: &str) -> Amount {
        Amount::parse(&AmountInput::new(text)).expect("금액")
    }

    #[derive(Clone)]
    enum SeriesScript {
        Values(Vec<Amount>),
        NoKey,
        Fails,
    }

    struct FakeMacro(BTreeMap<&'static str, SeriesScript>);

    impl MacroSeries for FakeMacro {
        fn daily_values(
            &self,
            series: &MacroSeriesId,
            _from: CalendarDate,
            _through: CalendarDate,
        ) -> impl Future<Output = Result<DataAvailability<Vec<MacroObservation>>, InformationError>> + Send
        {
            std::future::ready(match self.0.get(series.as_str()) {
                Some(SeriesScript::Values(values)) => Ok(DataAvailability::Available(
                    values
                        .iter()
                        .map(|value| {
                            MacroObservation::new(
                                series.clone(),
                                MacroFact::new(
                                    MetricValue::new(*value),
                                    MacroUnit::IndexPoints,
                                    date(2026_i32, 12, 4),
                                    MacroSource::Fred,
                                ),
                            )
                        })
                        .collect(),
                )),
                Some(SeriesScript::NoKey) => Ok(DataAvailability::NotConfigured),
                Some(SeriesScript::Fails) | None => Err(InformationError::InvalidResponse(
                    application::ResponseMismatch::Schema,
                )),
            })
        }
    }

    fn year_series(jump: &str) -> SeriesScript {
        let mut values: Vec<Amount> = ["4.00", "4.01", "4.02", "4.01"]
            .into_iter()
            .cycle()
            .take(230)
            .map(amount)
            .collect();
        values.extend(std::iter::repeat_n(amount(jump), 21));
        SeriesScript::Values(values)
    }

    fn all_series(volatility: SeriesScript) -> FakeMacro {
        FakeMacro(BTreeMap::from([
            ("UST_10Y", year_series("4.60")),
            ("DEXKOUS", year_series("4.30")),
            ("DCOILWTICO", year_series("4.01")),
            ("VIXCLS", volatility),
        ]))
    }

    #[test]
    fn macro_factors_are_computed_from_fetched_series() {
        let MacroFactorReading::Ready { factors, levels } =
            block_on(read_macro_factors(&all_series(year_series("3.50")), now()))
        else {
            panic!("거시 요인이 계산돼야 한다");
        };
        assert!(factors.long_rate.as_decimal().is_sign_positive());
        assert!(factors.usd_krw.as_decimal().is_sign_positive());
        assert!(factors.credit_vix.as_decimal().is_sign_negative());
        assert_eq!(factors.kr_exports, None);
        assert_eq!(levels.len(), 4_usize);
        assert_eq!(
            levels.first().map(|level| (level.kind, level.latest)),
            Some((MacroFactorKind::LongRate, amount("4.60")))
        );
    }

    #[test]
    fn missing_fred_key_and_failed_series_are_not_reported_as_neutral() {
        assert_eq!(
            block_on(read_macro_factors(&all_series(SeriesScript::NoKey), now())),
            MacroFactorReading::NotConfigured
        );
        assert_eq!(
            block_on(read_macro_factors(&all_series(SeriesScript::Fails), now())),
            MacroFactorReading::Unavailable
        );
        let short = SeriesScript::Values(vec![amount("20"); 30]);
        assert_eq!(
            block_on(read_macro_factors(&all_series(short), now())),
            MacroFactorReading::Unavailable
        );
    }

    #[derive(Clone, Copy)]
    enum ShareScript {
        Count,
        NoKey,
    }

    struct FakeDart {
        years: BTreeMap<i32, Result<DataAvailability<()>, ()>>,
        shares: ShareScript,
    }

    fn statement(symbol: &Symbol, period_end: CalendarDate, scale: &str) -> FinancialStatement {
        let lines = [
            ("BS: 자산총계", "900"),
            ("BS: 자본총계", "500"),
            ("BS: 현금및현금성자산", "100"),
            ("BS: 장기차입금", "50"),
            ("IS: 매출액", scale),
            ("IS: 영업이익", "120"),
            ("IS: 당기순이익", "90"),
            ("CF: 영업활동현금흐름", "150"),
            ("CF: 유형자산의취득", "-40"),
        ]
        .into_iter()
        .map(|(label, value)| {
            FinancialLine::new(
                UntrustedText::try_new(label).expect("계정"),
                FinancialFact::new(
                    MetricValue::new(amount(value)),
                    FinancialUnit::Currency(Currency::Krw),
                    period_end,
                    FinancialSource::Dart,
                ),
            )
        })
        .collect();
        FinancialStatement::new(symbol.clone(), period_end, lines)
    }

    impl Fundamentals for FakeDart {
        fn statements(
            &self,
            symbol: &Symbol,
            period_end: CalendarDate,
        ) -> impl Future<
            Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>,
        > + Send {
            let year = *period_end.year().as_i32();
            std::future::ready(match self.years.get(&year) {
                Some(Ok(DataAvailability::Available(()))) => {
                    Ok(DataAvailability::Available(vec![statement(
                        symbol,
                        period_end,
                        &format!("{}", 1_000_i32.saturating_add(year)),
                    )]))
                }
                Some(Ok(DataAvailability::NotConfigured)) => Ok(DataAvailability::NotConfigured),
                Some(Ok(DataAvailability::NoData)) | None => Ok(DataAvailability::NoData),
                Some(Err(())) => Err(InformationError::InvalidResponse(
                    application::ResponseMismatch::Schema,
                )),
            })
        }

        fn share_count(
            &self,
            _symbol: &Symbol,
            period_end: CalendarDate,
        ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
        {
            std::future::ready(Ok(match self.shares {
                ShareScript::Count => DataAvailability::Available(FinancialFact::new(
                    MetricValue::new(amount("1000")),
                    FinancialUnit::Count,
                    period_end,
                    FinancialSource::Dart,
                )),
                ShareScript::NoKey => DataAvailability::NotConfigured,
            }))
        }
    }

    fn symbol() -> Symbol {
        Symbol::try_new("005930").expect("종목")
    }

    #[test]
    fn annual_fundamentals_fall_back_one_year_when_latest_report_is_not_filed() {
        let dart = FakeDart {
            years: BTreeMap::from([
                (2025_i32, Ok(DataAvailability::NoData)),
                (2024_i32, Ok(DataAvailability::Available(()))),
                (2023_i32, Ok(DataAvailability::Available(()))),
            ]),
            shares: ShareScript::Count,
        };
        let FundamentalsReading::Ready(found) =
            block_on(read_annual_fundamentals(&dart, &symbol(), now()))
        else {
            panic!("재무가 있어야 한다");
        };
        assert_eq!(*found.fiscal_year.as_i32(), 2_024_i32);
        assert_eq!(found.latest.revenue, amount("3024"));
        assert_eq!(found.previous.revenue, amount("3023"));
        assert_eq!(found.latest.total_debt, amount("50"));
        assert_eq!(found.shares_outstanding, amount("1000"));
    }

    #[test]
    fn missing_dart_key_no_filings_and_errors_stay_distinct() {
        let keyless = FakeDart {
            years: BTreeMap::from([(2025_i32, Ok(DataAvailability::NotConfigured))]),
            shares: ShareScript::NoKey,
        };
        assert_eq!(
            block_on(read_annual_fundamentals(&keyless, &symbol(), now())),
            FundamentalsReading::NotConfigured
        );
        let empty = FakeDart {
            years: BTreeMap::new(),
            shares: ShareScript::Count,
        };
        assert_eq!(
            block_on(read_annual_fundamentals(&empty, &symbol(), now())),
            FundamentalsReading::NoData
        );
        let broken = FakeDart {
            years: BTreeMap::from([(2025_i32, Err(()))]),
            shares: ShareScript::Count,
        };
        assert_eq!(
            block_on(read_annual_fundamentals(&broken, &symbol(), now())),
            FundamentalsReading::Unavailable
        );
        let shares_without_key = FakeDart {
            years: BTreeMap::from([
                (2025_i32, Ok(DataAvailability::Available(()))),
                (2024_i32, Ok(DataAvailability::Available(()))),
            ]),
            shares: ShareScript::NoKey,
        };
        assert_eq!(
            block_on(read_annual_fundamentals(
                &shares_without_key,
                &symbol(),
                now()
            )),
            FundamentalsReading::NotConfigured
        );
    }
}
