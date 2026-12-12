use super::journal_review_day;
use crate::{
    CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond, OffsetSeconds, Timestamp,
    UnixSeconds,
};

const DEC_12_KST_MIDNIGHT: i64 = 1_765_465_200;

fn kst(hour: i64, minute: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(
            DEC_12_KST_MIDNIGHT
                .saturating_add(hour.saturating_mul(3_600))
                .saturating_add(minute.saturating_mul(60)),
        ),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn december(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2025),
        MonthNumber::new(12),
        DayNumber::new(day),
    )
    .expect("날짜")
}

#[test]
fn evening_run_reviews_the_same_korean_day() {
    assert_eq!(journal_review_day(kst(22, 0)), Ok(december(12)));
    assert_eq!(journal_review_day(kst(23, 59)), Ok(december(12)));
    assert_eq!(journal_review_day(kst(12, 0)), Ok(december(12)));
}

#[test]
fn run_before_korean_noon_reviews_the_previous_day() {
    assert_eq!(journal_review_day(kst(0, 0)), Ok(december(11)));
    assert_eq!(journal_review_day(kst(1, 0)), Ok(december(11)));
    assert_eq!(journal_review_day(kst(11, 59)), Ok(december(11)));
}

#[test]
fn review_day_ignores_the_offset_the_clock_reports() {
    let shifted = Timestamp::from_parts(
        UnixSeconds::new(DEC_12_KST_MIDNIGHT + 9 * 3_600),
        Nanosecond::new(0),
        OffsetSeconds::new(-18_000),
    )
    .expect("시각");
    assert_eq!(journal_review_day(shifted), Ok(december(11)));
}
