use crate::market_hours::MarketCalendarSource;
use crate::schedule_time::KST_OFFSET_SECONDS;
use application::Clock;
use domain::{
    CalendarDate, CalendarYear, DayNumber, KnownMarket, MarketCalendar, MarketSession, MonthNumber,
    Nanosecond, OffsetSeconds, SessionData, SessionInformation, SpanSeconds, TimeInterval,
    TimeSpan, Timestamp, WeekPart,
};
use std::sync::Arc;

const SECONDS_PER_HOUR: u64 = 3_600;
const SECONDS_PER_MINUTE: u64 = 60;
const KR_OPEN_SECONDS: u64 = 9 * SECONDS_PER_HOUR;
const KR_CLOSE_SECONDS: u64 = 15 * SECONDS_PER_HOUR + 30 * SECONDS_PER_MINUTE;
const US_OPEN_SECONDS: u64 = 9 * SECONDS_PER_HOUR + 30 * SECONDS_PER_MINUTE;
const US_CLOSE_SECONDS: u64 = 16 * SECONDS_PER_HOUR;
const US_MIDDAY_UTC_SECONDS: u64 = 15 * SECONDS_PER_HOUR;
const MAX_BUSINESS_DAY_SEARCH: u8 = 21;
const EPOCH_THURSDAY_OFFSET: i64 = 3;
const DAYS_PER_WEEK: i64 = 7;

const KR_EXTRA_HOLIDAYS: &[(i32, u8, u8)] = &[
    (2025, 1, 27),
    (2025, 1, 28),
    (2025, 1, 29),
    (2025, 1, 30),
    (2025, 5, 6),
    (2025, 6, 3),
    (2025, 10, 5),
    (2025, 10, 6),
    (2025, 10, 7),
    (2025, 10, 8),
    (2026, 2, 16),
    (2026, 2, 17),
    (2026, 2, 18),
    (2026, 5, 24),
    (2026, 5, 25),
    (2026, 6, 3),
    (2026, 9, 24),
    (2026, 9, 25),
    (2026, 9, 26),
    (2027, 2, 6),
    (2027, 2, 7),
    (2027, 2, 8),
    (2027, 2, 9),
    (2027, 5, 13),
    (2027, 9, 14),
    (2027, 9, 15),
    (2027, 9, 16),
    (2028, 1, 26),
    (2028, 1, 27),
    (2028, 1, 28),
    (2028, 4, 12),
    (2028, 5, 2),
    (2028, 10, 2),
    (2028, 10, 3),
    (2028, 10, 4),
    (2028, 10, 5),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketDayStatus {
    Open,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DayOfWeek {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchDirection {
    Backward,
    Forward,
}

pub struct ExchangeMarketCalendar<C: Clock> {
    clock: Arc<C>,
}

impl<C: Clock> std::fmt::Debug for ExchangeMarketCalendar<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExchangeMarketCalendar")
            .finish_non_exhaustive()
    }
}

impl<C: Clock> ExchangeMarketCalendar<C> {
    #[must_use]
    pub const fn new(clock: Arc<C>) -> Self {
        Self { clock }
    }
}

impl<C: Clock> MarketCalendarSource for ExchangeMarketCalendar<C> {
    fn calendar(&self, market: KnownMarket) -> Option<MarketCalendar> {
        market_calendar_at(market, self.clock.now())
    }
}

#[must_use]
pub fn market_day_status(market: KnownMarket, date: CalendarDate) -> MarketDayStatus {
    if date.week_part() == WeekPart::Weekend {
        return MarketDayStatus::Closed;
    }
    let holiday = match market {
        KnownMarket::Kr => is_kr_holiday(date),
        KnownMarket::Us => is_us_holiday(date),
    };
    if holiday {
        MarketDayStatus::Closed
    } else {
        MarketDayStatus::Open
    }
}

#[must_use]
pub fn valuation_day_status(date: CalendarDate) -> MarketDayStatus {
    match (
        market_day_status(KnownMarket::Kr, date),
        market_day_status(KnownMarket::Us, date),
    ) {
        (MarketDayStatus::Closed, MarketDayStatus::Closed) => MarketDayStatus::Closed,
        (MarketDayStatus::Open, MarketDayStatus::Open | MarketDayStatus::Closed)
        | (MarketDayStatus::Closed, MarketDayStatus::Open) => MarketDayStatus::Open,
    }
}

#[must_use]
pub fn market_calendar_at(market: KnownMarket, now: Timestamp) -> Option<MarketCalendar> {
    let today_date = now.in_exchange_zone(market).ok()?.offset_calendar_date();
    let previous_date = adjacent_open_day(market, today_date, SearchDirection::Backward)?;
    let next_date = adjacent_open_day(market, today_date, SearchDirection::Forward)?;
    let previous = market_session(market, previous_date, MarketDayStatus::Open)?;
    let today = market_session(market, today_date, market_day_status(market, today_date))?;
    let next = market_session(market, next_date, MarketDayStatus::Open)?;
    MarketCalendar::try_new(previous, today, next).ok()
}

fn adjacent_open_day(
    market: KnownMarket,
    from: CalendarDate,
    direction: SearchDirection,
) -> Option<CalendarDate> {
    let mut cursor = from;
    for _step in 0_u8..MAX_BUSINESS_DAY_SEARCH {
        cursor = shift_day(cursor, direction)?;
        if market_day_status(market, cursor) == MarketDayStatus::Open {
            return Some(cursor);
        }
    }
    None
}

fn shift_day(date: CalendarDate, direction: SearchDirection) -> Option<CalendarDate> {
    let utc_midnight = date.start_at_offset(OffsetSeconds::new(0)).ok()?;
    let shifted = match direction {
        SearchDirection::Backward => utc_midnight.checked_sub(TimeSpan::DAY).ok()?,
        SearchDirection::Forward => utc_midnight.checked_add(TimeSpan::DAY).ok()?,
    };
    Some(shifted.offset_calendar_date())
}

fn market_session(
    market: KnownMarket,
    date: CalendarDate,
    status: MarketDayStatus,
) -> Option<MarketSession> {
    let regular = match status {
        MarketDayStatus::Open => Some(regular_session_data(market, date)?),
        MarketDayStatus::Closed => None,
    };
    let information = match market {
        KnownMarket::Kr => SessionInformation::Kr {
            pre_market: None,
            regular_market: regular,
            after_market: None,
        },
        KnownMarket::Us => SessionInformation::Us {
            day_market: None,
            pre_market: None,
            regular_market: regular,
            after_market: None,
        },
    };
    MarketSession::try_new(date, information).ok()
}

fn regular_session_data(market: KnownMarket, date: CalendarDate) -> Option<SessionData> {
    let (offset, open_seconds, close_seconds) = match market {
        KnownMarket::Kr => (
            OffsetSeconds::new(KST_OFFSET_SECONDS),
            KR_OPEN_SECONDS,
            KR_CLOSE_SECONDS,
        ),
        KnownMarket::Us => {
            let utc_midnight = date.start_at_offset(OffsetSeconds::new(0)).ok()?;
            let midday = utc_midnight
                .checked_add(span_seconds(US_MIDDAY_UTC_SECONDS)?)
                .ok()?;
            let eastern = midday.in_exchange_zone(KnownMarket::Us).ok()?;
            (eastern.offset_seconds(), US_OPEN_SECONDS, US_CLOSE_SECONDS)
        }
    };
    let day_start = date.start_at_offset(offset).ok()?;
    let start_local = day_start.checked_add(span_seconds(open_seconds)?).ok()?;
    let end_local = day_start.checked_add(span_seconds(close_seconds)?).ok()?;
    let kst_offset = OffsetSeconds::new(KST_OFFSET_SECONDS);
    let start = Timestamp::from_parts(
        start_local.utc_seconds(),
        start_local.nanosecond(),
        kst_offset,
    )
    .ok()?;
    let end =
        Timestamp::from_parts(end_local.utc_seconds(), end_local.nanosecond(), kst_offset).ok()?;
    let interval = TimeInterval::try_new(start, end).ok()?;
    SessionData::try_new(interval, None).ok()
}

fn span_seconds(seconds: u64) -> Option<TimeSpan> {
    TimeSpan::try_new(SpanSeconds::new(seconds), Nanosecond::new(0)).ok()
}

fn day_of_week(date: CalendarDate) -> Option<DayOfWeek> {
    let epoch = CalendarDate::from_parts(
        CalendarYear::new(1970),
        MonthNumber::new(1),
        DayNumber::new(1),
    )
    .ok()?;
    let distance = *epoch.days_until(date).ok()?.as_i64();
    let index = distance
        .checked_add(EPOCH_THURSDAY_OFFSET)?
        .checked_rem_euclid(DAYS_PER_WEEK)?;
    match index {
        0 => Some(DayOfWeek::Monday),
        1 => Some(DayOfWeek::Tuesday),
        2 => Some(DayOfWeek::Wednesday),
        3 => Some(DayOfWeek::Thursday),
        4 => Some(DayOfWeek::Friday),
        5 => Some(DayOfWeek::Saturday),
        6 => Some(DayOfWeek::Sunday),
        _ => None,
    }
}

fn is_kr_holiday(date: CalendarDate) -> bool {
    const FIXED_SOLAR: &[(u8, u8)] = &[(1, 1), (5, 1), (6, 6)];
    let year = *date.year().as_i32();
    let month = *date.month().as_u8();
    let day = *date.day().as_u8();
    if KR_EXTRA_HOLIDAYS.contains(&(year, month, day)) {
        return true;
    }
    if FIXED_SOLAR.contains(&(month, day)) {
        return true;
    }
    let Some(weekday) = day_of_week(date) else {
        return false;
    };
    if is_kr_solar_with_substitute(month, day, weekday) {
        return true;
    }
    month == 12 && (day == 31 || ((day == 29 || day == 30) && weekday == DayOfWeek::Friday))
}

fn is_kr_solar_with_substitute(month: u8, day: u8, weekday: DayOfWeek) -> bool {
    const SUBSTITUTABLE: &[(u8, u8)] = &[(3, 1), (5, 5), (8, 15), (10, 3), (10, 9), (12, 25)];
    SUBSTITUTABLE.iter().any(|&(holiday_month, holiday_day)| {
        if month != holiday_month {
            return false;
        }
        if day == holiday_day {
            return true;
        }
        weekday == DayOfWeek::Monday
            && (day == holiday_day.saturating_add(1) || day == holiday_day.saturating_add(2))
    })
}

fn is_us_holiday(date: CalendarDate) -> bool {
    let year = *date.year().as_i32();
    let month = *date.month().as_u8();
    let day = *date.day().as_u8();
    let Some(weekday) = day_of_week(date) else {
        return false;
    };
    if is_us_new_years_day(month, day, weekday) {
        return true;
    }
    if is_us_observed_fixed(month, day, weekday, 7, 4)
        || is_us_observed_fixed(month, day, weekday, 12, 25)
    {
        return true;
    }
    if year >= 2_022_i32 && is_us_observed_fixed(month, day, weekday, 6, 19) {
        return true;
    }
    if is_us_floating_holiday(month, day, weekday) {
        return true;
    }
    good_friday(year) == Some(date)
}

fn is_us_new_years_day(month: u8, day: u8, weekday: DayOfWeek) -> bool {
    month == 1 && (day == 1 || (day == 2 && weekday == DayOfWeek::Monday))
}

fn is_us_observed_fixed(
    month: u8,
    day: u8,
    weekday: DayOfWeek,
    holiday_month: u8,
    holiday_day: u8,
) -> bool {
    if month != holiday_month {
        return false;
    }
    day == holiday_day
        || (weekday == DayOfWeek::Friday && day == holiday_day.saturating_sub(1))
        || (weekday == DayOfWeek::Monday && day == holiday_day.saturating_add(1))
}

fn is_us_floating_holiday(month: u8, day: u8, weekday: DayOfWeek) -> bool {
    let third_monday = weekday == DayOfWeek::Monday && (15_u8..=21_u8).contains(&day);
    let last_monday_31 = weekday == DayOfWeek::Monday && (25_u8..=31_u8).contains(&day);
    let first_monday = weekday == DayOfWeek::Monday && (1_u8..=7_u8).contains(&day);
    let fourth_thursday = weekday == DayOfWeek::Thursday && (22_u8..=28_u8).contains(&day);
    ((month == 1 || month == 2) && third_monday)
        || (month == 5 && last_monday_31)
        || (month == 9 && first_monday)
        || (month == 11 && fourth_thursday)
}

fn good_friday(year: i32) -> Option<CalendarDate> {
    let easter = gregorian_easter_sunday(year)?;
    let one_day_before = shift_day(easter, SearchDirection::Backward)?;
    shift_day(one_day_before, SearchDirection::Backward)
}

fn gregorian_easter_sunday(year: i32) -> Option<CalendarDate> {
    if year < 1_583_i32 {
        return None;
    }
    let cycle = year.checked_rem(19)?;
    let century = year.checked_div(100)?;
    let year_in_century = year.checked_rem(100)?;
    let leap_centuries = century.checked_div(4)?;
    let century_rem = century.checked_rem(4)?;
    let correction = century.checked_add(8)?.checked_div(25)?;
    let solar_shift = century
        .checked_sub(correction)?
        .checked_add(1)?
        .checked_div(3)?;
    let epact = 19_i32
        .checked_mul(cycle)?
        .checked_add(century)?
        .checked_sub(leap_centuries)?
        .checked_sub(solar_shift)?
        .checked_add(15)?
        .checked_rem_euclid(30)?;
    let leap_years = year_in_century.checked_div(4)?;
    let year_rem = year_in_century.checked_rem(4)?;
    let weekday_offset = 32_i32
        .checked_add(2_i32.checked_mul(century_rem)?)?
        .checked_add(2_i32.checked_mul(leap_years)?)?
        .checked_sub(epact)?
        .checked_sub(year_rem)?
        .checked_rem_euclid(7)?;
    let month_adjust = cycle
        .checked_add(11_i32.checked_mul(epact)?)?
        .checked_add(22_i32.checked_mul(weekday_offset)?)?
        .checked_div(451)?;
    let total = epact
        .checked_add(weekday_offset)?
        .checked_sub(7_i32.checked_mul(month_adjust)?)?
        .checked_add(114)?;
    let month = u8::try_from(total.checked_div(31)?).ok()?;
    let day = u8::try_from(total.checked_rem(31)?.checked_add(1)?).ok()?;
    CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .ok()
}
