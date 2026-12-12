use super::{JournalReviewCutoff, journal_review_days};
use crate::{
    CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond, OffsetSeconds, SpanSeconds,
    TimeError, Timestamp, UnixSeconds,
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

fn cutoff(hour: u64, minute: u64) -> JournalReviewCutoff {
    JournalReviewCutoff::after_kst_midnight(SpanSeconds::new(
        hour.saturating_mul(3_600)
            .saturating_add(minute.saturating_mul(60)),
    ))
    .expect("기준 시각")
}

#[test]
fn regular_evening_run_reviews_yesterday_then_today() {
    let ten_pm = cutoff(22, 0);
    assert_eq!(
        journal_review_days(kst(22, 0), ten_pm),
        Ok(vec![december(11), december(12)])
    );
    assert_eq!(
        journal_review_days(kst(23, 59), ten_pm),
        Ok(vec![december(11), december(12)])
    );
}

#[test]
fn catch_up_before_the_set_time_leaves_today_for_the_regular_run() {
    let ten_pm = cutoff(22, 0);
    assert_eq!(
        journal_review_days(kst(15, 0), ten_pm),
        Ok(vec![december(11)])
    );
    assert_eq!(
        journal_review_days(kst(21, 59), ten_pm),
        Ok(vec![december(11)])
    );
    assert_eq!(
        journal_review_days(kst(0, 30), ten_pm),
        Ok(vec![december(11)])
    );
}

#[test]
fn a_set_time_before_noon_never_reviews_the_day_that_just_began() {
    let one_am = cutoff(1, 0);
    assert_eq!(
        journal_review_days(kst(1, 0), one_am),
        Ok(vec![december(11)])
    );
    assert_eq!(
        journal_review_days(kst(11, 59), one_am),
        Ok(vec![december(11)])
    );
    for (hour, minute) in [(12, 0), (15, 0), (23, 59)] {
        assert_eq!(
            journal_review_days(kst(hour, minute), one_am),
            Ok(vec![december(11)]),
            "{hour}:{minute}"
        );
    }
    let last_morning_minute = cutoff(11, 59);
    assert_eq!(
        journal_review_days(kst(23, 59), last_morning_minute),
        Ok(vec![december(11)])
    );
}

#[test]
fn a_set_time_at_noon_or_later_adds_today_from_that_time() {
    let noon = cutoff(12, 0);
    assert_eq!(
        journal_review_days(kst(11, 59), noon),
        Ok(vec![december(11)])
    );
    assert_eq!(
        journal_review_days(kst(12, 0), noon),
        Ok(vec![december(11), december(12)])
    );
    let last_minute = cutoff(23, 59);
    assert_eq!(
        journal_review_days(kst(23, 58), last_minute),
        Ok(vec![december(11)])
    );
    assert_eq!(
        journal_review_days(kst(23, 59), last_minute),
        Ok(vec![december(11), december(12)])
    );
}

#[test]
fn review_days_ignore_the_offset_the_clock_reports() {
    let shifted = Timestamp::from_parts(
        UnixSeconds::new(DEC_12_KST_MIDNIGHT.saturating_add(22 * 3_600)),
        Nanosecond::new(0),
        OffsetSeconds::new(-18_000),
    )
    .expect("시각");
    assert_eq!(
        journal_review_days(shifted, cutoff(22, 0)),
        Ok(vec![december(11), december(12)])
    );
}

#[test]
fn cutoff_must_be_a_whole_minute_within_one_day() {
    for seconds in [86_400, 61, u64::MAX] {
        assert_eq!(
            JournalReviewCutoff::after_kst_midnight(SpanSeconds::new(seconds)),
            Err(TimeError::InvalidComponent),
            "{seconds}"
        );
    }
    JournalReviewCutoff::after_kst_midnight(SpanSeconds::new(86_340)).expect("23:59");
}

#[test]
fn days_outside_the_calendar_range_are_errors() {
    let first = Timestamp::from_parts(
        UnixSeconds::new(-62_135_596_800),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("1년 1월 1일");
    assert_eq!(
        journal_review_days(first, cutoff(22, 0)),
        Err(TimeError::OutOfRange)
    );
    let last = Timestamp::from_parts(
        UnixSeconds::new(253_402_300_799),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("9999년 12월 31일 끝");
    assert_eq!(
        journal_review_days(last, cutoff(22, 0)),
        Err(TimeError::OutOfRange)
    );
}
