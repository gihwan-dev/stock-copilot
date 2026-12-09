use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use application::RuleSignalExportWriter;
use domain::{
    CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond, OffsetSeconds,
    RuleSignalExportBundle, RuleSignalExportCount, Timestamp, UnixSeconds,
};

use super::{AtomicRuleSignalExporter, LATEST_EXPORT_FILENAME, export_directory};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn create(label: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = testkit::canonical_temp_dir()
            .expect("임시 루트")
            .join(format!(
                "sc-rule-export-{label}-{}-{seq}",
                std::process::id()
            ));
        fs::create_dir_all(&dir).expect("임시 폴더");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

fn ts_kst(year: i32, month: u8, day: u8) -> Timestamp {
    let midnight = CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .expect("날짜")
    .start_at_offset(OffsetSeconds::new(32_400))
    .expect("자정");
    Timestamp::from_parts(
        UnixSeconds::new(midnight.utc_seconds().as_i64().saturating_add(75_600)),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

#[test]
fn atomic_exporter_sets_private_permissions_and_leaves_no_temp_files() {
    let temp = TempDir::create("perms");
    let exporter = AtomicRuleSignalExporter::from_app_data_dir(&temp.0);
    let bundle = RuleSignalExportBundle::new(ts_kst(2026, 12, 6), Vec::new());

    let receipt = tauri::async_runtime::block_on(exporter.write_bundle(&bundle)).expect("저장");
    assert_eq!(receipt.entry_count(), RuleSignalExportCount::new(0));

    let dir = export_directory(&temp.0);
    let dir_mode = fs::metadata(&dir).expect("폴더").permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    let parent_mode = fs::metadata(dir.parent().expect("상위"))
        .expect("상위 메타")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(parent_mode, 0o700);

    let latest = dir.join(LATEST_EXPORT_FILENAME);
    let dated = dir.join("rule-signals-2026-12-06.json");
    assert_eq!(receipt.latest_path().as_path(), latest.as_path());
    assert_eq!(receipt.dated_path().as_path(), dated.as_path());

    for path in [&latest, &dated] {
        let mode = fs::metadata(path).expect("파일").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let raw = fs::read_to_string(path).expect("읽기");
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("JSON");
        assert_eq!(parsed["schema_version"], "rule-signal-export-v1");
        assert_eq!(parsed["entry_count"], 0_i32);
    }

    let entries: Vec<String> = fs::read_dir(&dir)
        .expect("목록")
        .map(|entry| {
            entry
                .expect("항목")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert!(!entries.iter().any(|name| name.contains(".tmp.")));
    assert_eq!(entries.len(), 2);

    let second = exporter.write_sync(&bundle).expect("덮어쓰기");
    assert_eq!(second.latest_path().as_path(), latest.as_path());
}
