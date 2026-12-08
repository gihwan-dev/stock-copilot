#[cfg(test)]
mod tests {
    use application::{DataAvailability, FinancialSource, FinancialUnit};
    use domain::{Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, MonthNumber};
    use sources::parse_dart_share_count;

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("date")
    }

    fn amount(text: &str) -> Amount {
        Amount::parse(&AmountInput::new(text)).expect("amount")
    }

    #[test]
    fn share_count_accepts_common_stock_synonym_and_total_fallbacks() {
        let common_stock = r#"{
            "status": "000",
            "list": [
                {"se": "보통주식", "istc_totqy": "30,450,000", "distb_stock_co": "29,100,000"},
                {"se": "합계", "istc_totqy": "31,000,000", "distb_stock_co": "29,600,000"}
            ]
        }"#;
        let DataAvailability::Available(fact) =
            parse_dart_share_count(date(2025, 12, 31), common_stock.as_bytes()).expect("parse")
        else {
            panic!("보통주식 파싱 기대");
        };
        assert_eq!(*fact.value().amount(), amount("29100000"));
        assert_eq!(fact.unit(), FinancialUnit::Count);
        assert_eq!(fact.source(), FinancialSource::Dart);

        let total_only = r#"{
            "status": "000",
            "list": [
                {"se": "합계", "istc_totqy": "12,500,000", "distb_stock_co": "-"}
            ]
        }"#;
        let DataAvailability::Available(fallback_total) =
            parse_dart_share_count(date(2025, 12, 31), total_only.as_bytes()).expect("parse")
        else {
            panic!("합계 폴백 기대");
        };
        assert_eq!(*fallback_total.value().amount(), amount("12500000"));

        let short_total = r#"{
            "status": "000",
            "list": [
                {"se": "계", "istc_totqy": "8,000,000", "distb_stock_co": "7,500,000"}
            ]
        }"#;
        let DataAvailability::Available(fallback_short) =
            parse_dart_share_count(date(2025, 12, 31), short_total.as_bytes()).expect("parse")
        else {
            panic!("계 폴백 기대");
        };
        assert_eq!(*fallback_short.value().amount(), amount("7500000"));
    }
}
