use std::collections::{BTreeMap, BTreeSet};

use application::{AccountSummary, CollectRecord, DecimalText, SinkFailure};
use domain::{
    CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond, OffsetSeconds, SpanSeconds,
    TimeSpan,
};
use notion_sink::{
    DashboardPrepared, PageMade, SUMMARY_MARK, SummaryLines, SummaryLinesError, ViewCounts,
    label_shape,
};

use crate::account_guard::{AccountNumbers, Mention, Origin, Shape, guard_shape};
use crate::sync_report::{BlockState, DashboardEntry, ViewsEntry};
use crate::toss::Failure;
use crate::toss_records::kst_instant;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AccountState {
    Fresh,
    Stale(BTreeSet<Failure>),
}

pub(crate) type AccountStates = BTreeMap<String, AccountState>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    AccountMatch,
    Unshaped,
    TooLarge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockResult {
    Refreshed,
    Held(Held),
    Failed(SinkFailure),
    Unprepared,
}

#[derive(Debug)]
pub(crate) struct DashboardPlan<'plan> {
    pub(crate) prepared: Option<DashboardPrepared>,
    pub(crate) accounts: &'plan AccountStates,
}

#[derive(Debug)]
struct Piece {
    shape: Shape,
    text: String,
}

#[derive(Debug, Default)]
struct Line(Vec<Piece>);

const MISSING: &str = "없음";

impl Line {
    fn push(mut self, shape: Shape, text: &str) -> Self {
        self.0.push(Piece {
            shape,
            text: text.to_owned(),
        });
        self
    }

    fn free(self, text: &str) -> Self {
        self.push(Shape::Free, text)
    }

    fn structured(self, text: &str) -> Self {
        self.push(Shape::Structured, text)
    }

    fn figure(self, value: Option<&DecimalText>, unit: &str) -> Self {
        match value {
            Some(found) => self.structured(found.as_str()).free(unit),
            None => self.free(MISSING),
        }
    }

    fn shown(self, value: Option<String>) -> Self {
        match value {
            Some(found) => self.structured(&found),
            None => self.free(MISSING),
        }
    }

    fn label(self, label: &str) -> Self {
        self.push(guard_shape(label_shape(label)), label)
    }

    fn text(&self) -> String {
        self.0.iter().map(|piece| piece.text.as_str()).collect()
    }
}

fn reasons(state: Option<&AccountState>, record: Option<&AccountSummary>) -> Option<String> {
    match (state, record) {
        (Some(AccountState::Fresh), Some(_)) => None,
        (Some(AccountState::Fresh), None) => Some(String::from("요약 없음")),
        (None, _) => Some(String::from("계좌를 받지 못함")),
        (Some(AccountState::Stale(failures)), _) if failures.is_empty() => {
            Some(String::from("사유 모름"))
        }
        (Some(AccountState::Stale(failures)), _) => Some(
            failures
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<String>>()
                .join("·"),
        ),
    }
}

fn heading(label: &str, state: Option<&AccountState>, record: Option<&AccountSummary>) -> Line {
    let line = Line::default().label(label).free(" · ");
    match (reasons(state, record), record) {
        (None, Some(found)) => line.structured(found.date.as_str()).free(" 기준"),
        (Some(cause), Some(found)) => line
            .free(&format!("이번 실행 갱신 못 함({cause}) · 앞 값 "))
            .structured(found.date.as_str())
            .free(" 기준"),
        (cause, None) => line.free(&format!(
            "이번 실행 갱신 못 함({}) · 앞 값 없음",
            cause.as_deref().map_or("요약 없음", |text| text)
        )),
    }
}

fn figures(record: &AccountSummary) -> [Line; 3] {
    let money = Line::default()
        .free("총자산 ")
        .figure(record.total_assets_krw.as_ref(), "원")
        .free(" · 총평가금액 ")
        .figure(record.total_market_value_krw.as_ref(), "원")
        .free(" · 주문 가능 현금 ")
        .figure(record.cash_krw.as_ref(), "원")
        .free(" · 오늘 손익 ")
        .figure(record.daily_pnl_krw.as_ref(), "원")
        .free(" · 평가 손익 ")
        .figure(record.unrealized_pnl_krw.as_ref(), "원")
        .free(" · 수익률 ")
        .figure(record.return_rate.as_ref(), "%");
    let spread = Line::default()
        .free("쏠림 상태 ")
        .free(
            record
                .concentration
                .as_ref()
                .map_or(MISSING, |word| word.as_str()),
        )
        .free(" · HHI ")
        .figure(record.hhi.as_ref(), "")
        .free(" · 실효 종목 수 ")
        .shown(
            record
                .effective_holdings
                .as_ref()
                .map(|value| two_places(value.as_str())),
        )
        .free(" · 최대 섹터 비중(보유 대비) ")
        .figure(record.max_sector_weight.as_ref(), "%");
    let rate = match (&record.fx_rate, &record.fx_as_of) {
        (Some(found), Some(at)) => {
            let shown = Line::default()
                .free("환율 ")
                .structured(found.as_str())
                .free("원 · 기준 ");
            match kst_minute(at.as_str()) {
                Some(local) => shown.structured(&local).free(" (KST)"),
                None => shown.structured(at.as_str()),
            }
        }
        (Some(found), None) => Line::default()
            .free("환율 ")
            .structured(found.as_str())
            .free("원"),
        (None, Some(_) | None) => Line::default().free("환율 쓰지 않음"),
    };
    [money, spread, rate]
}

fn latest(records: &[CollectRecord]) -> BTreeMap<String, &AccountSummary> {
    let mut found: BTreeMap<String, &AccountSummary> = BTreeMap::new();
    for record in records {
        let CollectRecord::AccountSummary(summary) = record else {
            continue;
        };
        let label = summary.account.as_str().to_owned();
        let newer = found
            .get(&label)
            .is_none_or(|known| known.date.as_str() <= summary.date.as_str());
        if newer {
            found.insert(label, summary);
        }
    }
    found
}

fn zone_seconds(zone: &str) -> Option<i32> {
    let (hour, minute) = zone.split_once(':')?;
    let hours = hour.parse::<i32>().ok()?.checked_mul(3_600)?;
    hours.checked_add(minute.parse::<i32>().ok()?.checked_mul(60)?)
}

fn clock_seconds(clock: &str) -> Option<u64> {
    let mut parts = clock.split(':');
    let (Some(hour), Some(minute), Some(second), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let whole = second
        .split_once('.')
        .map_or(second, |(whole, _fraction)| whole);
    let hours = hour.parse::<u64>().ok()?.checked_mul(3_600)?;
    let minutes = minute.parse::<u64>().ok()?.checked_mul(60)?;
    hours
        .checked_add(minutes)?
        .checked_add(whole.parse::<u64>().ok()?)
}

fn calendar(date: &str) -> Option<CalendarDate> {
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    CalendarDate::from_parts(
        CalendarYear::new(year.parse().ok()?),
        MonthNumber::new(month.parse().ok()?),
        DayNumber::new(day.parse().ok()?),
    )
    .ok()
}

fn kst_minute(instant: &str) -> Option<String> {
    let (date, rest) = instant.split_once('T')?;
    let (clock, offset) = if let Some(clock) = rest.strip_suffix('Z') {
        (clock, 0_i32)
    } else if let Some((clock, zone)) = rest.rsplit_once('+') {
        (clock, zone_seconds(zone)?)
    } else {
        let (clock, zone) = rest.rsplit_once('-')?;
        (clock, zone_seconds(zone)?.checked_neg()?)
    };
    let span =
        TimeSpan::try_new(SpanSeconds::new(clock_seconds(clock)?), Nanosecond::new(0)).ok()?;
    let at = calendar(date)?
        .start_at_offset(OffsetSeconds::new(offset))
        .ok()?
        .checked_add(span)
        .ok()?;
    let local = kst_instant(at)?;
    let (day, time) = local.split_once('T')?;
    Some(format!("{day} {}", time.get(..5)?))
}

fn two_places(value: &str) -> String {
    let (sign, digits) = value
        .strip_prefix('-')
        .map_or(("", value), |rest| ("-", rest));
    let Some((whole, fraction)) = digits.split_once('.') else {
        return value.to_owned();
    };
    let rounded = fraction
        .get(..2)
        .zip(fraction.get(2..3))
        .and_then(|(kept, next)| {
            let joined = format!("{whole}{kept}").parse::<u128>().ok()?;
            if next.parse::<u8>().ok()? >= 5 {
                joined.checked_add(1)
            } else {
                Some(joined)
            }
        });
    let parts = rounded
        .filter(|_joined| fraction.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|hundredths| Some((hundredths.checked_div(100)?, hundredths.checked_rem(100)?)));
    match parts {
        Some((units, cents)) => format!("{sign}{units}.{cents:02}"),
        None => value.to_owned(),
    }
}

fn lines(records: &[CollectRecord], states: &AccountStates, synced: &str) -> Vec<Line> {
    let summaries = latest(records);
    let labels: BTreeSet<&String> = states.keys().chain(summaries.keys()).collect();
    let mut found = vec![
        Line::default()
            .free(SUMMARY_MARK)
            .structured(synced)
            .free(" (KST)"),
    ];
    for label in labels {
        let record = summaries.get(label).copied();
        found.push(heading(label, states.get(label), record));
        if let Some(summary) = record {
            found.extend(figures(summary));
        }
    }
    found
}

pub(crate) fn summary_lines(
    records: &[CollectRecord],
    states: &AccountStates,
    synced_at: &str,
    guard: Option<&AccountNumbers>,
) -> Result<SummaryLines, Held> {
    let numbers = guard.ok_or(Held::Unshaped)?;
    let synced = kst_minute(synced_at).ok_or(Held::Unshaped)?;
    let built = lines(records, states, &synced);
    let pieces = built
        .iter()
        .flat_map(|line| line.0.iter())
        .map(|piece| (piece.shape, piece.text.as_str()));
    match numbers.mentions_any(pieces, Origin::Toss) {
        Mention::Found => return Err(Held::AccountMatch),
        Mention::Clear => {}
    }
    SummaryLines::try_new(built.iter().map(Line::text).collect()).map_err(held)
}

const fn held(error: SummaryLinesError) -> Held {
    match error {
        SummaryLinesError::Empty | SummaryLinesError::Unmarked => Held::Unshaped,
        SummaryLinesError::TooMany | SummaryLinesError::TooLong => Held::TooLarge,
    }
}

fn views_text(views: &Result<ViewCounts, SinkFailure>) -> String {
    match views {
        Ok(counts) => format!(
            "보기 새로 만든 것 {}개, 고친 것 {}개, 정리 {}개",
            counts.created, counts.updated, counts.removed
        ),
        Err(_failure) => String::from("보기 만들지 못함"),
    }
}

const fn block_text(block: BlockResult) -> &'static str {
    match block {
        BlockResult::Refreshed => "요약 블록 갱신",
        BlockResult::Held(Held::AccountMatch) => "요약 블록 보내지 않음(계좌번호 일치)",
        BlockResult::Held(Held::Unshaped) => "요약 블록 만들지 못함",
        BlockResult::Held(Held::TooLarge) => "요약 블록 보내지 않음(너무 김)",
        BlockResult::Failed(_) => "요약 블록 갱신 못 함",
        BlockResult::Unprepared => "페이지 준비 못 함",
    }
}

pub(crate) fn note(prepared: Option<&DashboardPrepared>, block: BlockResult) -> String {
    let views = prepared.map_or_else(
        || String::from("보기 만들지 못함"),
        |found| views_text(&found.views),
    );
    format!("대시보드: {}, {views}", block_text(block))
}

const fn block_state(block: BlockResult) -> BlockState {
    match block {
        BlockResult::Refreshed => BlockState::Refreshed,
        BlockResult::Held(Held::AccountMatch) => BlockState::HeldAccountMatch,
        BlockResult::Held(Held::Unshaped) => BlockState::HeldUnshaped,
        BlockResult::Held(Held::TooLarge) => BlockState::HeldTooLarge,
        BlockResult::Failed(_) => BlockState::Failed,
        BlockResult::Unprepared => BlockState::PageUnprepared,
    }
}

pub(crate) fn dashboard_entry(
    prepared: Option<&DashboardPrepared>,
    block: BlockResult,
) -> DashboardEntry {
    DashboardEntry {
        line: note(prepared, block),
        block: block_state(block),
        views: prepared
            .and_then(|found| found.views.as_ref().ok())
            .map(ViewsEntry::from),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Health {
    Whole,
    Troubled,
}

pub(crate) fn health(prepared: Option<&DashboardPrepared>, block: BlockResult) -> Health {
    let ready = prepared.and_then(|found| {
        matches_page(found.page)?;
        found.views.ok().map(|_counts| ())
    });
    match (ready, block) {
        (Some(()), BlockResult::Refreshed) => Health::Whole,
        (
            Some(()) | None,
            BlockResult::Refreshed
            | BlockResult::Held(_)
            | BlockResult::Failed(_)
            | BlockResult::Unprepared,
        ) => Health::Troubled,
    }
}

const fn matches_page(page: Result<PageMade, SinkFailure>) -> Option<()> {
    match page {
        Ok(PageMade::Created | PageMade::Existing) => Some(()),
        Err(_) => None,
    }
}

pub(crate) fn block_message(block: BlockResult) -> Option<String> {
    match block {
        BlockResult::Refreshed | BlockResult::Unprepared => None,
        BlockResult::Held(Held::AccountMatch) => Some(String::from(
            "대시보드 요약 블록 글자에 계좌번호로 보이는 숫자가 있어 고치지 않았습니다. 노션에 있는 요약은 그대로 둡니다.",
        )),
        BlockResult::Held(Held::Unshaped) => Some(String::from(
            "대시보드 요약 블록을 만들지 못했습니다. 노션에 있는 요약은 그대로 둡니다.",
        )),
        BlockResult::Held(Held::TooLarge) => Some(String::from(
            "대시보드 요약이 노션 블록 하나에 담기에 너무 깁니다(줄 수나 줄 길이). 노션에 있는 요약은 그대로 둡니다.",
        )),
        BlockResult::Failed(failure) => Some(format!(
            "대시보드 요약 블록을 고치지 못했습니다. {failure} 다시 실행하면 마저 고칩니다."
        )),
    }
}

pub(crate) fn prepared_messages(prepared: &DashboardPrepared) -> Vec<String> {
    match (prepared.page, prepared.views) {
        (Err(failure), _) => vec![format!(
            "노션 '계좌 대시보드' 페이지를 준비하지 못했습니다. {failure} 다시 실행하면 마저 만듭니다."
        )],
        (Ok(_), Err(failure)) => vec![format!(
            "대시보드 보기를 만들지 못했습니다. {failure} 요약 블록과 표 적재는 계속합니다. 다시 실행하면 마저 만들고, 계속 안 되면 노션의 '계좌 대시보드' 페이지에 보기를 직접 추가하세요."
        )],
        (Ok(_), Ok(_)) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use application::CollectRecord;

    use super::{AccountState, AccountStates, Held, kst_minute, summary_lines, two_places};
    use super::{BlockResult, block_message};
    use crate::account_guard::AccountNumbers;
    use crate::records::parse_line;
    use crate::toss::Failure;

    const SYNCED: &str = "2026-03-26T16:05:00+09:00";

    fn record(total: &str) -> CollectRecord {
        let line = format!(
            "{{\"kind\":\"account_summary\",\"date\":\"2026-03-26\",\"account\":\"계좌 1\",\"total_market_value_krw\":\"1440000\",\"cash_krw\":\"5000000\",\"total_assets_krw\":\"{total}\",\"unrealized_pnl_krw\":\"140000\",\"return_rate\":\"10.77\",\"max_sector_weight\":\"100\",\"hhi\":\"0.5\",\"effective_holdings\":\"2.281128\",\"concentration\":\"쏠림\",\"fx_rate\":\"1350.5\",\"fx_as_of\":\"2026-03-26T09:00:00+09:00\",\"daily_pnl_krw\":\"20000\"}}"
        );
        parse_line(&line, 1).expect("record")
    }

    fn guard() -> AccountNumbers {
        AccountNumbers::from_numbers(["98765437731"]).expect("guard")
    }

    fn states(state: AccountState) -> AccountStates {
        AccountStates::from([(String::from("계좌 1"), state)])
    }

    #[test]
    fn a_fresh_account_lists_the_record_values_as_they_are() {
        let lines = summary_lines(
            &[record("6440000")],
            &states(AccountState::Fresh),
            SYNCED,
            Some(&guard()),
        )
        .expect("lines");
        assert_eq!(
            lines.as_lines(),
            [
                "마지막 동기화 2026-03-26 16:05 (KST)",
                "계좌 1 · 2026-03-26 기준",
                "총자산 6440000원 · 총평가금액 1440000원 · 주문 가능 현금 5000000원 · 오늘 손익 20000원 · 평가 손익 140000원 · 수익률 10.77%",
                "쏠림 상태 쏠림 · HHI 0.5 · 실효 종목 수 2.28 · 최대 섹터 비중(보유 대비) 100%",
                "환율 1350.5원 · 기준 2026-03-26 09:00 (KST)",
            ]
        );
    }

    #[test]
    fn a_stale_account_names_its_reasons_and_keeps_the_earlier_values() {
        let failures = BTreeSet::from([Failure::NoRate, Failure::Server]);
        let lines = summary_lines(
            &[record("6440000")],
            &states(AccountState::Stale(failures)),
            SYNCED,
            Some(&guard()),
        )
        .expect("lines");
        let second = lines.as_lines().get(1).expect("heading");
        assert!(
            second.starts_with("계좌 1 · 이번 실행 갱신 못 함("),
            "{second}"
        );
        assert!(second.contains("환율 없음"), "{second}");
        assert!(second.ends_with(") · 앞 값 2026-03-26 기준"), "{second}");
    }

    #[test]
    fn an_account_without_any_record_says_there_are_no_earlier_values() {
        let lines = summary_lines(
            &[],
            &states(AccountState::Stale(BTreeSet::from([Failure::NoRate]))),
            SYNCED,
            Some(&guard()),
        )
        .expect("lines");
        assert_eq!(
            lines.as_lines(),
            [
                "마지막 동기화 2026-03-26 16:05 (KST)",
                "계좌 1 · 이번 실행 갱신 못 함(환율 없음) · 앞 값 없음",
            ]
        );
    }

    #[test]
    fn a_figure_equal_to_an_account_number_is_held_back() {
        let held = summary_lines(
            &[record("98765437731")],
            &states(AccountState::Fresh),
            SYNCED,
            Some(&guard()),
        );
        assert_eq!(held.map(|_lines| ()), Err(Held::AccountMatch));
    }

    #[test]
    fn without_a_guard_or_a_readable_time_nothing_is_sent() {
        let fresh = states(AccountState::Fresh);
        let records = [record("6440000")];
        assert_eq!(
            summary_lines(&records, &fresh, SYNCED, None).map(|_lines| ()),
            Err(Held::Unshaped)
        );
        assert_eq!(
            summary_lines(&records, &fresh, "2026-03-26 16:05", Some(&guard())).map(|_lines| ()),
            Err(Held::Unshaped)
        );
    }

    #[test]
    fn too_many_accounts_for_one_block_are_held_as_too_large() {
        let crowded: AccountStates = (1_u32..=120_u32)
            .map(|index| (format!("계좌 {index}"), AccountState::Fresh))
            .collect();
        assert_eq!(
            summary_lines(&[], &crowded, SYNCED, Some(&guard())).map(|_lines| ()),
            Err(Held::TooLarge)
        );
        assert_eq!(
            block_message(BlockResult::Held(Held::TooLarge)),
            Some(String::from(
                "대시보드 요약이 노션 블록 하나에 담기에 너무 깁니다(줄 수나 줄 길이). 노션에 있는 요약은 그대로 둡니다."
            ))
        );
    }

    #[test]
    fn instants_are_shown_to_the_minute_in_seoul_time() {
        for (instant, shown) in [
            ("2026-12-16T22:01:06+09:00", "2026-12-16 22:01"),
            ("2026-12-16T13:01:06Z", "2026-12-16 22:01"),
            ("2026-12-16T20:30:00.250-05:00", "2026-12-17 10:30"),
            ("2026-12-31T23:59:59+09:00", "2026-12-31 23:59"),
        ] {
            assert_eq!(kst_minute(instant).as_deref(), Some(shown), "{instant}");
        }
        for broken in [
            "2026-12-16 22:01",
            "2026-13-16T22:01:06+09:00",
            "2026-12-16T22:01+09:00",
        ] {
            assert_eq!(kst_minute(broken), None, "{broken}");
        }
    }

    #[test]
    fn long_fractions_are_shown_with_two_places() {
        for (value, shown) in [
            ("2.281128", "2.28"),
            ("2.285", "2.29"),
            ("9.999", "10.00"),
            ("-1.005", "-1.01"),
            ("2", "2"),
            ("2.5", "2.5"),
            ("2.50", "2.50"),
            ("2.1x9", "2.1x9"),
        ] {
            assert_eq!(two_places(value), shown, "{value}");
        }
    }
}
