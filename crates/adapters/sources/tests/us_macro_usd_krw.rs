#[cfg(test)]
mod tests {
    use application::{MacroSource, MacroUnit};
    use domain::{Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, MonthNumber};
    use sources::{FredSeries, build_fred_observations_url, parse_fred_observations_json};

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("date")
    }

    #[test]
    fn usd_krw_series_uses_dexkous_and_skips_missing_dots() {
        let url =
            build_fred_observations_url(FredSeries::UsdKrw, date(2025, 1, 1), date(2025, 1, 31));
        assert!(url.contains("series_id=DEXKOUS"), "{url}");
        let body = br#"{"observations":[
            {"date":"2025-01-02","value":"1466.50"},
            {"date":"2025-01-03","value":"."},
            {"date":"2025-01-06","value":"1458.10"}
        ]}"#;
        let parsed = parse_fred_observations_json(
            body,
            FredSeries::UsdKrw,
            date(2025, 1, 1),
            date(2025, 1, 31),
        )
        .expect("parse");
        assert_eq!(parsed.len(), 2_usize);
        assert_eq!(parsed[0].series().as_str(), "DEXKOUS");
        assert_eq!(parsed[0].fact().unit(), MacroUnit::KrwPerUsd);
        assert_eq!(parsed[0].fact().source(), &MacroSource::Fred);
        assert_eq!(
            parsed[1].fact().value().amount(),
            &Amount::parse(&AmountInput::new("1458.10")).expect("amount")
        );
    }
}
