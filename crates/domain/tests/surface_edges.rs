#[cfg(test)]
mod tests {
    use domain::{
        AcquisitionPrice, AdjustmentBasis, CalendarDate, CalendarYear, Candle, CandleObservation,
        CandlePeriod, CandleStatus, CandleTime, CommonShare, Currency, DailyChangeError,
        DailyProfitLoss, DayNumber, DeepResearchWindow, DisplayInstrumentName, ExternalUrlInput,
        ExternalUrlRejection, Holding, HoldingObservation, HourlyOrderLimit, IndicatorCandleRow,
        IndicatorDayAge, IndicatorDayError, InstrumentId, KnownMarket, ListingStatus,
        MarketCalendar, MarketIndicatorCandle, MarketSession, MasterCode, MasterInstrument,
        MasterInstrumentRow, MasterSecurityType, Money, MoneyError, MonthNumber, Nanosecond,
        NumericInput, OffsetSeconds, Ohlcv, OrderCount, OrderRateDecision, ParsedExternalUrl,
        Price, PriceAdjustment, Quantity, Ratio, ReportedHolding, ResolvedOrderInstrument,
        SessionData, SessionInformation, Symbol, TimeError, TimeInterval, Timestamp,
        TriggerJudgement, UnixSeconds, WeeklyReviewSlot, closed_estimate_reference,
        closing_change_breakdown, daily_change, daily_move_trigger, deep_research_window,
        evaluate_hourly_order_limit, indicator_day_age, news_burst_trigger, settle_indicator_day,
        weekly_review_slot,
    };

    const LAST_UTC_SECOND: i64 = 253_402_300_799;
    const FIRST_UTC_SECOND: i64 = -62_135_596_800;
    const HOUR: i64 = 3_600;
    const DAY_SECONDS: i64 = 86_400;

    fn utc(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("UTC 시각")
    }

    fn before_last(seconds: i64) -> Timestamp {
        utc(LAST_UTC_SECOND.checked_sub(seconds).expect("상한 근처"))
    }

    fn after_first(seconds: i64) -> Timestamp {
        utc(FIRST_UTC_SECOND.checked_add(seconds).expect("하한 근처"))
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn number(raw: &str) -> NumericInput {
        NumericInput::try_new(raw).expect("입력")
    }

    fn money(raw: &str, currency: Currency) -> Money {
        Money::parse(&number(raw), currency).expect("금액")
    }

    fn price(raw: &str, currency: Currency) -> Price {
        Price::parse(&number(raw), currency).expect("가격")
    }

    #[test]
    fn day_start_rejects_an_offset_outside_the_clock_range() {
        let day = date(2026, 12, 3);
        assert_eq!(
            day.start_at_offset(OffsetSeconds::new(93_600)),
            Err(TimeError::InvalidComponent),
            "26시간 오프셋은 시계로 표현할 수 없다"
        );
        assert_eq!(
            day.start_at_offset(OffsetSeconds::new(32_400))
                .map(Timestamp::offset_seconds),
            Ok(OffsetSeconds::new(32_400)),
            "KST 자정은 만들 수 있다"
        );
    }

    #[test]
    fn eastern_zone_is_only_defined_from_2007() {
        let first_2007 = utc(1_167_609_600);
        assert_eq!(
            utc(1_167_609_599).in_exchange_zone(KnownMarket::Us),
            Err(TimeError::OutOfRange),
            "2006년 마지막 초는 미국 시간대 규칙 밖"
        );
        assert_eq!(
            first_2007
                .in_exchange_zone(KnownMarket::Us)
                .map(Timestamp::offset_seconds),
            Ok(OffsetSeconds::new(-18_000)),
            "2007년 첫 초는 동부 표준시"
        );
    }

    #[test]
    fn deep_research_opening_past_the_last_representable_day_is_an_error() {
        let closed_near_end = before_last(HOUR - 1);
        assert!(
            deep_research_window(closed_near_end).is_err(),
            "9999-12-31 08시 KST의 다음 열림은 표현할 수 없다"
        );
        assert_eq!(
            deep_research_window(before_last(15 * HOUR)),
            Ok(DeepResearchWindow::Closed {
                opens_at: before_last(11 * HOUR - 1),
            }),
            "9999-12-31 17시 59분 KST는 같은 날 22시 KST에 열린다"
        );
    }

    #[test]
    fn weekly_review_after_the_last_kst_day_is_out_of_range() {
        let last_kst_second = before_last(9 * HOUR);
        assert_eq!(
            weekly_review_slot(before_last(9 * HOUR - 1)),
            Err(TimeError::OutOfRange),
            "KST 날짜가 10000년이 되면 계산할 수 없다"
        );
        assert_eq!(
            weekly_review_slot(last_kst_second),
            Ok(WeeklyReviewSlot::NotDue),
            "9999-12-31 KST 23:59:59는 계산된다"
        );
    }

    fn limit_one() -> HourlyOrderLimit {
        HourlyOrderLimit::try_new(OrderCount::new(1)).expect("한도")
    }

    #[test]
    fn rate_limit_retry_time_at_the_calendar_end_is_exact_and_past_it_is_rollback() {
        let fits = before_last(HOUR);
        assert_eq!(
            evaluate_hourly_order_limit(limit_one(), fits, &[fits]),
            OrderRateDecision::Exceeded {
                limit: limit_one(),
                recent_count: OrderCount::new(1),
                retry_at: utc(LAST_UTC_SECOND),
            },
            "재시도 시각이 표현 상한과 같으면 그대로 알린다"
        );
        let overflows = before_last(HOUR - 1);
        assert_eq!(
            evaluate_hourly_order_limit(limit_one(), overflows, &[overflows]),
            OrderRateDecision::ClockRollback,
            "재시도 시각을 표현할 수 없으면 막는다"
        );
    }

    #[test]
    fn news_burst_window_before_year_one_is_undetermined() {
        assert_eq!(
            news_burst_trigger(&[], after_first(HOUR - 1)),
            TriggerJudgement::Undetermined,
            "한 시간 전이 1년 1월 1일보다 앞이면 판단하지 않는다"
        );
        assert_eq!(
            news_burst_trigger(&[], after_first(HOUR)),
            TriggerJudgement::Quiet,
            "한 시간 전이 정확히 하한이면 판단한다"
        );
    }

    #[test]
    fn daily_move_that_cannot_be_scaled_is_undetermined() {
        let huge = price("79000000000000000000000000000", Currency::Krw);
        let one = price("1", Currency::Krw);
        assert_eq!(
            daily_move_trigger(&one, &huge),
            TriggerJudgement::Undetermined,
            "변동폭×100이 넘치면 판단하지 않는다"
        );
        assert_eq!(
            daily_move_trigger(&huge, &one),
            TriggerJudgement::Undetermined,
            "기준×임계 비율이 넘치면 판단하지 않는다"
        );
        assert_eq!(
            daily_move_trigger(&price("100", Currency::Krw), &price("105", Currency::Krw)),
            TriggerJudgement::Triggered,
            "정확히 5%는 깨운다"
        );
        assert_eq!(
            daily_move_trigger(
                &price("100", Currency::Krw),
                &price("104.99", Currency::Krw)
            ),
            TriggerJudgement::Quiet,
            "5% 미만은 조용하다"
        );
    }

    #[test]
    fn daily_change_whose_move_needs_more_digits_than_money_holds_is_an_arithmetic_error() {
        let tiny = price("0.0000000001", Currency::Usd);
        let huge = price("79000000000000000000", Currency::Usd);
        assert_eq!(
            daily_change(&tiny, &huge).map(|_| ()),
            Err(DailyChangeError::Arithmetic(MoneyError::PrecisionLoss)),
            "변동폭이 30자리를 넘으면 계산 오류"
        );
        assert_eq!(
            daily_change(&price("1", Currency::Usd), &price("2", Currency::Usd)).map(|_| ()),
            Ok(()),
            "보통 값은 계산된다"
        );
    }

    #[test]
    fn external_url_without_a_path_reports_the_host_problem_first() {
        let parse = |raw: &str| ParsedExternalUrl::parse(&ExternalUrlInput::new(raw)).map(|_| ());
        assert_eq!(
            parse("https://example"),
            Err(ExternalUrlRejection::InvalidHost),
            "최상위 도메인이 없는 호스트"
        );
        assert_eq!(
            parse("https://example.com"),
            Err(ExternalUrlRejection::InvalidPath),
            "호스트는 맞고 경로가 없다"
        );
    }

    fn kr_holding(index: usize, daily: Option<&str>) -> Holding {
        let base = ReportedHolding::new(
            money("1000", Currency::Krw),
            money("10", Currency::Krw),
            Ratio::parse(&number("0.01")).expect("비율"),
        )
        .expect("보고");
        let reported = match daily {
            Some(amount) => base
                .with_daily_profit_loss(DailyProfitLoss::new(
                    money(amount, Currency::Krw),
                    Ratio::parse(&number("0.01")).expect("비율"),
                ))
                .expect("일간"),
            None => base,
        };
        Holding::new(
            ResolvedOrderInstrument::reported_by_broker(
                Symbol::try_new(&format!("{index:06}")).expect("심볼"),
                KnownMarket::Kr,
            )
            .expect("종목"),
            Quantity::parse(&number("3")).expect("수량"),
            AcquisitionPrice::try_new(money("11", Currency::Krw)).expect("원가"),
            HoldingObservation::new(None, Some(reported), utc(1_800_000_000)),
        )
        .expect("보유")
    }

    #[test]
    fn reported_holding_without_daily_value_is_counted_as_unreported() {
        let held = [kr_holding(1, None), kr_holding(2, Some("500"))];
        let breakdown = closing_change_breakdown(&held, Currency::Krw)
            .expect("합산")
            .expect("국내");
        assert_eq!(
            breakdown.reported().as_usize(),
            1,
            "일간 값이 있는 것만 보고"
        );
        assert_eq!(breakdown.unreported().as_usize(), 1, "일간 값 없는 보유");
        assert_eq!(breakdown.total(), money("500", Currency::Krw), "합계");
    }

    const LISTED_SHARE: &str = "3900000000000000000000000000";

    fn many(count: usize) -> Vec<Holding> {
        (1..=count)
            .map(|index| kr_holding(index, Some(LISTED_SHARE)))
            .collect()
    }

    #[test]
    fn omitted_total_that_overflows_is_an_error() {
        assert_eq!(
            closing_change_breakdown(&many(42), Currency::Krw),
            Err(MoneyError::Overflow),
            "생략분 22건 합이 넘친다"
        );
    }

    #[test]
    fn listed_plus_omitted_that_overflows_is_an_error() {
        assert_eq!(
            closing_change_breakdown(&many(21), Currency::Krw),
            Err(MoneyError::Overflow),
            "표시 20건과 생략 1건의 합이 넘친다"
        );
        let fits = closing_change_breakdown(&many(20), Currency::Krw)
            .expect("합산")
            .expect("국내");
        assert_eq!(
            fits.total(),
            money("78000000000000000000000000000", Currency::Krw),
            "20건까지는 표현된다"
        );
    }

    fn us_master(listing: &str) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new(listing).expect("시장"),
            symbol: Symbol::try_new("AAPL").expect("심볼"),
            instrument_id: InstrumentId::try_new("us-aapl").expect("ID"),
            name: DisplayInstrumentName::try_new("애플").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Usd,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: None,
            observed_at: utc(1_167_000_000),
        })
        .expect("마스터")
    }

    fn day_start(day: CalendarDate) -> i64 {
        *day.start_at_offset(OffsetSeconds::new(0))
            .expect("자정")
            .utc_seconds()
            .as_i64()
    }

    fn segment(day: CalendarDate, start: i64, end: i64) -> SessionData {
        SessionData::try_new(
            TimeInterval::try_new(utc_at(day, start), utc_at(day, end)).expect("구간"),
            None,
        )
        .expect("세션")
    }

    fn us_row(day: CalendarDate) -> MarketSession {
        MarketSession::try_new(
            day,
            SessionInformation::Us {
                day_market: None,
                pre_market: Some(segment(day, 9 * HOUR, 14 * HOUR)),
                regular_market: Some(segment(day, 14 * HOUR + 1_800, 21 * HOUR)),
                after_market: None,
            },
        )
        .expect("미국 행")
    }

    fn us_calendar(days: [CalendarDate; 3]) -> MarketCalendar {
        let [previous, today, next] = days;
        MarketCalendar::try_new(us_row(previous), us_row(today), us_row(next)).expect("달력")
    }

    fn daily_candle(
        master: &MasterInstrument,
        day: CalendarDate,
        close: Price,
        at: Timestamp,
    ) -> Candle {
        let volume = Quantity::parse(&number("5")).expect("거래량");
        Candle::try_new(
            master.row().instrument_id.clone(),
            CandleTime::try_new(utc(day_start(day)), CandlePeriod::Daily).expect("일봉 시각"),
            PriceAdjustment::Adjusted(AdjustmentBasis::new(at)),
            Ohlcv::try_new(close, close, close, close, volume).expect("값"),
            CandleObservation::new(at, CandleStatus::Finalized),
        )
        .expect("일봉")
    }

    fn utc_at(day: CalendarDate, seconds: i64) -> Timestamp {
        utc(day_start(day).checked_add(seconds).expect("시각"))
    }

    fn reference(
        master: &MasterInstrument,
        days: [CalendarDate; 3],
        close: Price,
    ) -> Option<domain::EstimateContext> {
        let [_, today, next] = days;
        let at = utc_at(next, 3 * HOUR);
        let candle = daily_candle(master, today, close, at);
        closed_estimate_reference(master, at, &us_calendar(days), &[candle])
    }

    fn new_year_2007() -> [CalendarDate; 3] {
        [date(2006, 12, 31), date(2007, 1, 1), date(2007, 1, 2)]
    }

    fn new_year_eve_2006() -> [CalendarDate; 3] {
        [date(2006, 12, 30), date(2006, 12, 31), date(2007, 1, 1)]
    }

    fn last_days_of_2006() -> [CalendarDate; 3] {
        [date(2006, 12, 29), date(2006, 12, 30), date(2006, 12, 31)]
    }

    #[test]
    fn us_overnight_reference_exists_when_both_instants_are_in_eastern_rules() {
        let master = us_master("NASDAQ");
        let found = reference(&master, new_year_2007(), price("190", Currency::Usd))
            .expect("2007년 종가 기준");
        assert_eq!(
            found.reference().price(),
            price("190", Currency::Usd),
            "종가"
        );
        assert_eq!(
            found.close_at().map(Timestamp::offset_seconds),
            Some(OffsetSeconds::new(-18_000)),
            "마감 시각은 동부 표준시"
        );
    }

    #[test]
    fn us_overnight_reference_is_absent_when_any_instant_precedes_eastern_rules() {
        let master = us_master("NASDAQ");
        assert!(
            reference(&master, new_year_eve_2006(), price("190", Currency::Usd)).is_none(),
            "2006년 마감 시각은 동부 시간으로 옮길 수 없다"
        );
        assert!(
            reference(&master, last_days_of_2006(), price("190", Currency::Usd)).is_none(),
            "2006년 현재 시각은 동부 시간으로 옮길 수 없다"
        );
    }

    #[test]
    fn overnight_reference_needs_a_close_in_the_instrument_currency() {
        let master = us_master("NASDAQ");
        assert!(
            reference(&master, new_year_2007(), price("190", Currency::Krw)).is_none(),
            "원화 종가는 달러 종목의 기준이 될 수 없다"
        );
    }

    #[test]
    fn overnight_reference_needs_a_known_market_and_a_finished_regular_session() {
        assert!(
            reference(
                &us_master("OTCBB"),
                new_year_2007(),
                price("190", Currency::Usd)
            )
            .is_none(),
            "알 수 없는 시장"
        );
        let master = us_master("NASDAQ");
        let days = new_year_2007();
        let [previous, ..] = days;
        let before_first_close = utc_at(previous, 14 * HOUR + 900);
        let candle = daily_candle(
            &master,
            previous,
            price("190", Currency::Usd),
            before_first_close,
        );
        assert!(
            closed_estimate_reference(&master, before_first_close, &us_calendar(days), &[candle])
                .is_none(),
            "끝난 정규장이 없으면 기준이 없다"
        );
    }

    fn index_candle(start: Timestamp, collected: Timestamp) -> MarketIndicatorCandle {
        MarketIndicatorCandle::from_response(
            MasterCode::try_new("KOSPI").expect("지수"),
            CandlePeriod::Daily,
            &IndicatorCandleRow {
                timestamp: start,
                open: number("2800"),
                high: number("2820"),
                low: number("2790"),
                close: number("2810"),
                volume: number("10"),
            },
            collected,
        )
        .expect("지수 일봉")
    }

    #[test]
    fn index_candle_whose_kst_day_is_past_year_9999_is_invalid() {
        let after_last_kst_day = before_last(9 * HOUR - 1);
        let candle = index_candle(after_last_kst_day, after_last_kst_day);
        assert_eq!(
            indicator_day_age(&candle),
            Err(IndicatorDayError::InvalidTime),
            "KST 날짜가 10000년이다"
        );
        assert_eq!(
            settle_indicator_day(candle, None).map(|settled| settled.status()),
            Err(IndicatorDayError::InvalidTime),
            "정리도 같은 오류"
        );
    }

    #[test]
    fn index_candle_on_the_last_kst_day_has_no_representable_day_end() {
        let last_kst_morning = before_last(15 * HOUR);
        let candle = index_candle(last_kst_morning, last_kst_morning);
        assert_eq!(
            indicator_day_age(&candle),
            Err(IndicatorDayError::InvalidTime),
            "9999-12-31 KST의 끝은 표현할 수 없다"
        );
        let day_before = before_last(DAY_SECONDS + 15 * HOUR);
        assert_eq!(
            indicator_day_age(&index_candle(day_before, day_before)),
            Ok(IndicatorDayAge::Current(date(9999, 12, 30))),
            "하루 전은 계산된다"
        );
    }

    #[test]
    fn todays_index_candle_against_a_holiday_session_is_a_mismatch() {
        let day = date(2026, 6, 11);
        let start = utc_at(day, 0);
        let candle = index_candle(start, utc_at(day, HOUR));
        assert_eq!(
            indicator_day_age(&candle),
            Ok(IndicatorDayAge::Current(day)),
            "오늘 일봉"
        );
        let holiday = MarketSession::try_new(
            day,
            SessionInformation::Kr {
                pre_market: None,
                regular_market: None,
                after_market: None,
            },
        )
        .expect("휴장일");
        assert_eq!(
            settle_indicator_day(candle, Some(&holiday)).map(|settled| settled.status()),
            Err(IndicatorDayError::SessionMismatch),
            "정규장이 없는 날에는 마감을 판단할 수 없다"
        );
    }
}
