use application::{RunRecord, TableCounts};
use domain::Timestamp;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

use crate::properties::{Properties, PropertyError, count, date, rich_text, select};
use crate::rows::Row;
use crate::schema::KEY_PROPERTY;

pub(crate) fn rfc3339(at: Timestamp) -> Option<String> {
    let offset = UtcOffset::from_whole_seconds(*at.offset_seconds().as_i32()).ok()?;
    OffsetDateTime::from_unix_timestamp(*at.utc_seconds().as_i64())
        .ok()?
        .replace_nanosecond(*at.nanosecond().as_u32())
        .ok()?
        .to_offset(offset)
        .format(&Rfc3339)
        .ok()
}

fn counts_line(counts: &TableCounts) -> String {
    format!(
        "추가 {}, 갱신 {}, 건너뜀 {}, 실패 {}, 보관 {}, 중복 정리 {}",
        counts.added,
        counts.updated,
        counts.skipped,
        counts.failed,
        counts.archived,
        counts.deduplicated
    )
}

pub(crate) fn run_row(run: &RunRecord, note: Option<&str>) -> Result<Row, PropertyError> {
    let at = rfc3339(run.at).ok_or(PropertyError::InvalidTime)?;
    let totals = run.report.totals();
    let detail = run
        .report
        .tables
        .iter()
        .map(|row| format!("{}: {}", row.table, counts_line(&row.counts)))
        .chain(note.map(String::from))
        .collect::<Vec<String>>()
        .join("\n");
    let key = format!("{at}|{}", run.target);
    let mut properties = Properties::default();
    properties
        .set(KEY_PROPERTY, crate::properties::title(&key)?)
        .set("실행 시각", date(&at))
        .set("대상", select(Some(&run.target.to_string()))?)
        .set("결과", select(Some(&run.outcome.to_string()))?)
        .set("추가", count(*totals.added.as_usize()))
        .set("갱신", count(*totals.updated.as_usize()))
        .set("건너뜀", count(*totals.skipped.as_usize()))
        .set("실패", count(*totals.failed.as_usize()))
        .set("보관", count(*totals.archived.as_usize()))
        .set("중복 정리", count(*totals.deduplicated.as_usize()))
        .set(
            "종류별 결과",
            rich_text(Some(detail.as_str()).filter(|text| !text.is_empty()))?,
        );
    Ok(Row {
        key,
        properties: properties.into_value(),
    })
}
