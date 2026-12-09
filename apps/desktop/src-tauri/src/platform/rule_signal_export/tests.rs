use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use application::{RuleSignalExportWriter, SystemFailure, SystemPort, SystemPortError};
use domain::{
    CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond, OffsetSeconds,
    RuleSignalExportBundle, RuleSignalExportCount, Timestamp, UnixSeconds,
};

use super::{
    AtomicRuleSignalExporter, LATEST_EXPORT_FILENAME, RULE_SIGNAL_EXPORTS_PARENT, export_directory,
};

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

    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).expect("권한 완화");
    fs::set_permissions(
        dir.parent().expect("상위"),
        fs::Permissions::from_mode(0o755),
    )
    .expect("상위 권한 완화");

    let second = exporter.write_sync(&bundle).expect("덮어쓰기");
    assert_eq!(second.latest_path().as_path(), latest.as_path());

    let tightened_dir_mode = fs::metadata(&dir).expect("폴더").permissions().mode() & 0o777;
    assert_eq!(tightened_dir_mode, 0o700);
    let tightened_parent_mode = fs::metadata(dir.parent().expect("상위"))
        .expect("상위 메타")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(tightened_parent_mode, 0o700);
    let file_mode = fs::metadata(&latest).expect("파일").permissions().mode() & 0o777;
    assert_eq!(file_mode, 0o600);
}

#[test]
fn atomic_exporter_rejects_symlink_exports_and_subdir_directories() {
    let temp = TempDir::create("symlink-dir");
    let victim_dir = temp.0.join("victim-dir");
    fs::create_dir_all(&victim_dir).expect("외부 폴더");
    let exports_link = temp.0.join(RULE_SIGNAL_EXPORTS_PARENT);
    symlink(&victim_dir, &exports_link).expect("상위 심볼릭 링크");

    let bundle = RuleSignalExportBundle::new(ts_kst(2026, 12, 6), Vec::new());
    let exporter = AtomicRuleSignalExporter::from_app_data_dir(&temp.0);
    let parent_err = exporter
        .write_sync(&bundle)
        .expect_err("심볼릭 링크 exports 거부");
    assert_eq!(
        parent_err,
        SystemPortError::new(SystemPort::Repository, SystemFailure::PermissionDenied)
    );
    assert_eq!(fs::read_dir(&victim_dir).expect("목록").count(), 0);

    let subdir_temp = TempDir::create("symlink-subdir");
    let victim_sub = subdir_temp.0.join("victim-sub");
    fs::create_dir_all(&victim_sub).expect("외부 하위 폴더");
    let exports_real = subdir_temp.0.join(RULE_SIGNAL_EXPORTS_PARENT);
    fs::create_dir_all(&exports_real).expect("exports 폴더");
    let rule_signals_link = export_directory(&subdir_temp.0);
    symlink(&victim_sub, &rule_signals_link).expect("하위 심볼릭 링크");

    let sub_exporter = AtomicRuleSignalExporter::from_app_data_dir(&subdir_temp.0);
    let sub_err = sub_exporter
        .write_sync(&bundle)
        .expect_err("심볼릭 링크 rule-signals 거부");
    assert_eq!(
        sub_err,
        SystemPortError::new(SystemPort::Repository, SystemFailure::PermissionDenied)
    );
    assert_eq!(fs::read_dir(&victim_sub).expect("목록").count(), 0);
}

#[test]
fn atomic_exporter_rejects_symlink_target_files_without_leaving_temp_files() {
    let temp = TempDir::create("symlink-target");
    let dir = export_directory(&temp.0);
    fs::create_dir_all(&dir).expect("폴더");
    let victim_file = temp.0.join("victim.json");
    fs::write(&victim_file, "keep-original").expect("외부 파일");

    let latest_link = dir.join(LATEST_EXPORT_FILENAME);
    symlink(&victim_file, &latest_link).expect("최신 심볼릭 링크");

    let bundle = RuleSignalExportBundle::new(ts_kst(2026, 12, 6), Vec::new());
    let exporter = AtomicRuleSignalExporter::from_app_data_dir(&temp.0);
    let latest_err = exporter
        .write_sync(&bundle)
        .expect_err("최신 대상 심볼릭 링크 거부");
    assert_eq!(
        latest_err,
        SystemPortError::new(SystemPort::Repository, SystemFailure::PermissionDenied)
    );
    assert_eq!(
        fs::read_to_string(&victim_file).expect("외부 파일 보존"),
        "keep-original"
    );
    assert!(
        fs::symlink_metadata(&latest_link)
            .expect("링크 유지")
            .file_type()
            .is_symlink()
    );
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

    let dated_temp = TempDir::create("symlink-dated");
    let dated_dir = export_directory(&dated_temp.0);
    fs::create_dir_all(&dated_dir).expect("폴더");
    let dated_victim = dated_temp.0.join("victim-dated.json");
    fs::write(&dated_victim, "keep-dated").expect("외부 파일");
    let dated_link = dated_dir.join("rule-signals-2026-12-06.json");
    symlink(&dated_victim, &dated_link).expect("날짜 심볼릭 링크");

    let dated_exporter = AtomicRuleSignalExporter::from_app_data_dir(&dated_temp.0);
    let dated_err = dated_exporter
        .write_sync(&bundle)
        .expect_err("날짜 대상 심볼릭 링크 거부");
    assert_eq!(
        dated_err,
        SystemPortError::new(SystemPort::Repository, SystemFailure::PermissionDenied)
    );
    assert_eq!(
        fs::read_to_string(&dated_victim).expect("외부 파일 보존"),
        "keep-dated"
    );
    assert!(!dated_dir.join(LATEST_EXPORT_FILENAME).exists());
}
