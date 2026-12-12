use super::{
    JournalEntry, JournalEntryId, JournalText, JournalTextError, journal_date, journal_days,
};
use crate::{
    CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond, OffsetSeconds, Timestamp,
    UnixSeconds,
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn date(day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(day),
    )
    .expect("날짜")
}

fn entry(id: u64, day: u8, seconds: i64, text: &str) -> JournalEntry {
    JournalEntry {
        id: JournalEntryId::new(id),
        date: date(day),
        text: JournalText::try_new(text).expect("글"),
        written_at: at(seconds),
    }
}

#[test]
fn text_trims_edges_and_keeps_inner_lines() {
    let text = JournalText::try_new("  \r\n오늘 반도체 비중이 걱정된다.\r\n내일 다시 본다.  \n")
        .expect("글");
    assert_eq!(
        text.as_str(),
        "오늘 반도체 비중이 걱정된다.\n내일 다시 본다."
    );
    let lone = JournalText::try_new("첫 줄\r둘째 줄").expect("글");
    assert_eq!(lone.as_str(), "첫 줄\n둘째 줄");
}

#[test]
fn text_rejects_blank_and_overlong_input() {
    assert_eq!(JournalText::try_new(" \n\t "), Err(JournalTextError::Empty));
    assert_eq!(JournalText::try_new(""), Err(JournalTextError::Empty));
    let limit = "가".repeat(4_000);
    assert_eq!(
        JournalText::try_new(&limit).map(|text| text.as_str().chars().count()),
        Ok(4_000)
    );
    let over = "가".repeat(4_001);
    assert_eq!(JournalText::try_new(&over), Err(JournalTextError::TooLong));
    let padded = format!("  {limit}  ");
    assert_eq!(
        JournalText::try_new(&padded).map(|text| text.as_str().chars().count()),
        Ok(4_000)
    );
}

#[test]
fn text_drops_control_characters_but_keeps_lines_and_tabs() {
    let text = JournalText::try_new("가\u{0}나\u{1b}[31m\t다\n라\u{7f}").expect("글");
    assert_eq!(text.as_str(), "가나[31m\t다\n라");
    assert_eq!(
        JournalText::try_new("\u{0}\u{1}\u{2}"),
        Err(JournalTextError::Empty)
    );
}

#[test]
fn oversized_input_is_refused_before_it_is_normalized() {
    let spaces = " ".repeat(65_536);
    assert_eq!(
        JournalText::try_new(&format!("{spaces}가")),
        Err(JournalTextError::TooLong)
    );
    assert_eq!(
        JournalText::try_new(&format!("{}가", " ".repeat(65_533)))
            .map(|text| text.as_str().to_owned()),
        Ok(String::from("가"))
    );
}

#[test]
fn journal_date_uses_korean_calendar_day() {
    let before_midnight = 1_796_914_799_i64;
    let after_midnight = 1_796_914_800_i64;
    assert_eq!(journal_date(at(before_midnight)), Ok(date(10)));
    assert_eq!(journal_date(at(after_midnight)), Ok(date(11)));
    let utc = Timestamp::from_parts(
        UnixSeconds::new(after_midnight),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각");
    assert_eq!(journal_date(utc), Ok(date(11)));
}

#[test]
fn days_are_newest_first_and_entries_read_in_written_order() {
    let days = journal_days(vec![
        entry(4, 11, 300, "넷"),
        entry(1, 10, 100, "하나"),
        entry(3, 11, 200, "셋"),
        entry(2, 10, 100, "둘"),
        entry(5, 9, 50, "다섯"),
    ]);
    let shape: Vec<(CalendarDate, Vec<u64>)> = days
        .iter()
        .map(|day| {
            (
                day.date,
                day.entries.iter().map(|item| *item.id.as_u64()).collect(),
            )
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            (date(11), vec![3, 4]),
            (date(10), vec![1, 2]),
            (date(9), vec![5]),
        ]
    );
    assert_eq!(journal_days(Vec::new()), Vec::new());
}
