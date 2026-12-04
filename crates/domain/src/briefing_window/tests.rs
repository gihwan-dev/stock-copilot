use super::{WindowCover, briefing_window};
use crate::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};

const NOW: i64 = 1_796_000_000;
const WEEK: i64 = 604_800;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

#[test]
fn without_an_earlier_briefing_the_window_is_the_last_seven_days() {
    let window = briefing_window(None, at(NOW));
    assert_eq!(window.since(), at(NOW - WEEK));
    assert_eq!(window.until(), at(NOW));
    let table = [
        (NOW - WEEK - 1, WindowCover::Outside),
        (NOW - WEEK, WindowCover::Inside),
        (NOW - 1, WindowCover::Inside),
        (NOW, WindowCover::Inside),
        (NOW + 1, WindowCover::Outside),
    ];
    for (seconds, expected) in table {
        assert_eq!(window.cover(at(seconds)), expected, "{seconds}");
    }
}

#[test]
fn the_window_starts_at_the_previous_briefing_of_the_same_kind() {
    let previous = NOW - 86_400;
    let window = briefing_window(Some(at(previous)), at(NOW));
    let table = [
        (previous - 1, WindowCover::Outside),
        (previous, WindowCover::Inside),
        (previous + 1, WindowCover::Inside),
        (NOW, WindowCover::Inside),
        (NOW + 1, WindowCover::Outside),
    ];
    for (seconds, expected) in table {
        assert_eq!(window.cover(at(seconds)), expected, "{seconds}");
    }
}

#[test]
fn a_previous_briefing_older_than_a_week_is_capped_at_seven_days() {
    for previous in [NOW - WEEK - 1, NOW - WEEK * 9] {
        let window = briefing_window(Some(at(previous)), at(NOW));
        assert_eq!(window.since(), at(NOW - WEEK), "{previous}");
        assert_eq!(window.cover(at(NOW - WEEK - 1)), WindowCover::Outside);
    }
    let edge = briefing_window(Some(at(NOW - WEEK)), at(NOW));
    assert_eq!(edge.since(), at(NOW - WEEK));
    let inside = briefing_window(Some(at(NOW - WEEK + 1)), at(NOW));
    assert_eq!(inside.since(), at(NOW - WEEK + 1));
}

#[test]
fn a_previous_briefing_that_is_not_earlier_than_now_falls_back_to_seven_days() {
    for previous in [NOW, NOW + 60] {
        let window = briefing_window(Some(at(previous)), at(NOW));
        assert_eq!(window.since(), at(NOW - WEEK), "{previous}");
    }
}

#[test]
fn a_time_too_early_to_step_back_a_week_keeps_an_empty_window_at_that_time() {
    let now = Timestamp::from_parts(
        UnixSeconds::new(-62_135_596_800),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("1년 1월 1일");
    let window = briefing_window(None, now);
    assert_eq!(window.since(), now);
    assert_eq!(window.until(), now);
    assert_eq!(window.cover(now), WindowCover::Inside);
}
