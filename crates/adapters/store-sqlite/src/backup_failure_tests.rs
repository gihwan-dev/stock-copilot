use crate::sql::audit_tests as sql;
use crate::tests::{Fixture, clock, key, runtime, timestamp};
use crate::{
    AuditStore, BackupCause, BackupDirectory, BackupOutcome, BackupStage, Database, DatabasePath,
    create_backup, restore_latest_backup,
};
use application::{AuditEntry, AuditKind, AuditLog, RestoreOutcome};
use domain::InstrumentId;

fn entry(id: &str) -> AuditEntry {
    AuditEntry::new(
        timestamp(),
        AuditKind::SignalRaised(InstrumentId::try_new(id).expect("id")),
    )
}

fn names(directory: &BackupDirectory) -> Vec<String> {
    let mut found = std::fs::read_dir(directory.as_path())
        .expect("read")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .into_string()
                .expect("utf8")
        })
        .collect::<Vec<_>>();
    found.sort();
    found
}

fn audit_rows(db: &Database) -> i64 {
    runtime()
        .block_on(
            db.read(|connection| connection.query_row(sql::COUNT, [], |row| row.get::<_, i64>(0))),
        )
        .expect("count")
}

#[test]
fn daily_backup_creates_a_missing_private_backup_directory() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let backups = BackupDirectory::new(fixture.path().with_file_name("backups"));
    assert!(!backups.as_path().exists());
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("open");
    let rt = runtime();
    rt.block_on(AuditStore::new(&db).append(&entry("KR-1")))
        .expect("append");
    assert_eq!(
        rt.block_on(create_backup(&db, &backups, &key(), &clock()))
            .expect("backup"),
        BackupOutcome::Created
    );
    assert_eq!(names(&backups), vec![String::from("2024-08-12.db")]);
    let mode = std::fs::metadata(backups.as_path())
        .expect("meta")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    rt.block_on(db.close()).expect("close");
}

#[test]
fn backup_failure_names_the_failed_stage_and_cause() {
    let fixture = Fixture::new();
    let blocked = fixture.path().with_file_name("backups");
    std::fs::write(&blocked, b"not a directory").expect("seed");
    let backups = BackupDirectory::new(blocked.join("nested"));
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("open");
    let rt = runtime();
    let failure = rt
        .block_on(create_backup(&db, &backups, &key(), &clock()))
        .expect_err("blocked");
    assert_eq!(failure.stage(), BackupStage::Directory);
    assert_eq!(failure.cause(), BackupCause::Io(Some(20_i32)));
    assert_eq!(failure.code(), "directory:io-20");
    rt.block_on(db.close()).expect("close");
}

#[test]
fn restore_without_a_backup_directory_keeps_the_current_database() {
    let fixture = Fixture::new();
    let backups = BackupDirectory::new(fixture.path().with_file_name("backups"));
    let path = DatabasePath::new(fixture.path());
    let rt = runtime();
    let db = Database::open(&path, &key(), &clock()).expect("open");
    rt.block_on(AuditStore::new(&db).append(&entry("KR-1")))
        .expect("append");
    let (current, outcome) = rt
        .block_on(restore_latest_backup(db, &path, &backups, &key(), &clock()))
        .expect("restore");
    assert_eq!(outcome, RestoreOutcome::NoVerifiedBackup);
    assert_eq!(audit_rows(&current), 1);
    rt.block_on(current.close()).expect("close");
}
