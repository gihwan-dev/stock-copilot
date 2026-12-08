#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use application::{
        DataAvailability, InformationError, MacroFact, MacroFactorReading, MacroObservation,
        MacroSeries, MacroSeriesId, MacroSource, MacroUnit, MetricValue, read_macro_factors,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond,
        OffsetSeconds, Timestamp, UnixSeconds,
    };

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut pinned = Box::pin(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("expected immediate completion"),
        }
    }

    fn now() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_796_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("ts")
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("date")
    }

    fn amt(raw: &str) -> Amount {
        Amount::parse(&AmountInput::new(raw)).expect("amount")
    }

    #[derive(Clone)]
    enum Script {
        Values(Vec<Amount>, MacroSource),
        NotConfigured,
        NoData,
    }

    struct EcosFakeMacro(BTreeMap<&'static str, Script>);

    impl MacroSeries for EcosFakeMacro {
        fn daily_values(
            &self,
            series: &MacroSeriesId,
            _from: CalendarDate,
            _through: CalendarDate,
        ) -> impl Future<Output = Result<DataAvailability<Vec<MacroObservation>>, InformationError>> + Send
        {
            std::future::ready(match self.0.get(series.as_str()) {
                Some(Script::Values(values, source)) => Ok(DataAvailability::Available(
                    values
                        .iter()
                        .map(|value| {
                            MacroObservation::new(
                                series.clone(),
                                MacroFact::new(
                                    MetricValue::new(*value),
                                    MacroUnit::IndexPoints,
                                    date(2026_i32, 11, 30),
                                    source.clone(),
                                ),
                            )
                        })
                        .collect(),
                )),
                Some(Script::NotConfigured) | None => Ok(DataAvailability::NotConfigured),
                Some(Script::NoData) => Ok(DataAvailability::NoData),
            })
        }
    }

    fn daily_series(jump: &str) -> Script {
        let mut values: Vec<Amount> = ["4.00", "4.01", "4.02", "4.01"]
            .into_iter()
            .cycle()
            .take(230)
            .map(amt)
            .collect();
        values.extend(std::iter::repeat_n(amt(jump), 21));
        Script::Values(values, MacroSource::Fred)
    }

    fn monthly_export_series(latest: &str) -> Script {
        let mut values: Vec<Amount> = ["100", "101", "100", "102"]
            .into_iter()
            .cycle()
            .take(35)
            .map(amt)
            .collect();
        values.push(amt(latest));
        Script::Values(values, MacroSource::BokEcos)
    }

    fn base_map(ecos_exports: Script) -> EcosFakeMacro {
        EcosFakeMacro(BTreeMap::from([
            ("UST_10Y", daily_series("4.60")),
            ("DEXKOUS", daily_series("4.30")),
            ("DCOILWTICO", daily_series("4.01")),
            ("VIXCLS", daily_series("3.50")),
            ("ECOS_403Y001_T", ecos_exports),
        ]))
    }

    #[test]
    fn read_macro_factors_populates_kr_exports_from_ecos_when_available() {
        let MacroFactorReading::Ready { factors, levels } = block_on(read_macro_factors(
            &base_map(monthly_export_series("145")),
            now(),
        )) else {
            panic!("expected ready");
        };
        assert_eq!(levels.len(), 4_usize);
        let export_z = factors.kr_exports.expect("kr_exports z-score");
        assert!(export_z.as_decimal().is_sign_positive());
    }

    #[test]
    fn read_macro_factors_keeps_core_factors_ready_when_ecos_is_unconfigured_or_empty() {
        for script in [Script::NotConfigured, Script::NoData] {
            let MacroFactorReading::Ready { factors, levels } =
                block_on(read_macro_factors(&base_map(script), now()))
            else {
                panic!("core factors should stay ready");
            };
            assert_eq!(levels.len(), 4_usize);
            assert_eq!(factors.kr_exports, None);
        }
    }
}
