use crate::sql::audit_tests as sql;
use crate::sql::backup_tests as backup_sql;
use crate::tests::{Fixture, clock, key, runtime, timestamp};
use crate::{
    AuditStore, BackupCause, BackupDirectory, BackupFailureKind, BackupOutcome, BackupStage,
    Database, DatabasePath, create_backup, restore_latest_backup,
};
use application::{AuditEntry, AuditKind, AuditLog, RestoreOutcome, RetryDelay, SystemFailure};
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

fn finished_backups(names: &[String]) -> Vec<&String> {
    names
        .iter()
        .filter(|name| {
            std::path::Path::new(name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("db"))
        })
        .collect()
}

#[test]
fn forged_audit_chain_fails_backup_at_the_audit_chain_check() {
    let fixture = Fixture::new();
    let backups = BackupDirectory::new(fixture.path().with_file_name("backups"));
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("open");
    let rt = runtime();
    rt.block_on(db.write(|transaction| transaction.execute_batch(sql::INSERT_FIRST_FORGED)))
        .expect("forged first row");
    let failure = rt
        .block_on(create_backup(&db, &backups, &key(), &clock()))
        .expect_err("forged");
    assert_eq!(failure.stage(), BackupStage::AuditChain);
    assert_eq!(failure.cause(), BackupCause::Rejected);
    assert_eq!(failure.kind(), BackupFailureKind::Verification);
    assert_eq!(failure.code(), "audit_chain:rejected");
    assert_eq!(failure.by_kind("verification", "operation"), "verification");
    assert_eq!(names(&backups), Vec::<String>::new());
    rt.block_on(db.close()).expect("close");
}

#[test]
fn broken_constraint_fails_backup_at_the_quick_check() {
    let fixture = Fixture::new();
    let path = DatabasePath::new(fixture.path());
    let backups = BackupDirectory::new(fixture.path().with_file_name("backups"));
    let rt = runtime();
    let db = Database::open(&path, &key(), &clock()).expect("open");
    let raw = rusqlite::Connection::open(path.as_path()).expect("raw");
    crate::connection::apply_key(&raw, &key()).expect("key");
    raw.execute_batch(backup_sql::BREAK_NOT_NULL)
        .expect("break");
    raw.close().expect("close raw");
    let failure = rt
        .block_on(create_backup(&db, &backups, &key(), &clock()))
        .expect_err("broken");
    assert_eq!(failure.stage(), BackupStage::QuickCheck);
    assert_eq!(failure.cause(), BackupCause::Rejected);
    assert_eq!(failure.kind(), BackupFailureKind::Verification);
    assert_eq!(failure.code(), "quick_check:rejected");
    assert_eq!(finished_backups(&names(&backups)), Vec::<&String>::new());
    rt.block_on(db.close()).expect("close");
}

#[test]
fn existing_backup_directory_is_made_private_and_symlinks_are_refused() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let open_dir = fixture.path().with_file_name("backups");
    std::fs::create_dir_all(&open_dir).expect("dir");
    std::fs::set_permissions(&open_dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let linked = fixture.path().with_file_name("linked");
    std::os::unix::fs::symlink(&open_dir, &linked).expect("link");
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("open");
    let rt = runtime();
    let refused = rt
        .block_on(create_backup(
            &db,
            &BackupDirectory::new(linked),
            &key(),
            &clock(),
        ))
        .expect_err("symlink");
    assert_eq!(refused.code(), "directory:rejected");
    assert_eq!(refused.kind(), BackupFailureKind::Operation);
    assert_eq!(refused.by_kind("verification", "operation"), "operation");
    assert_eq!(
        names(&BackupDirectory::new(open_dir.clone())),
        Vec::<String>::new()
    );
    let backups = BackupDirectory::new(open_dir);
    rt.block_on(create_backup(&db, &backups, &key(), &clock()))
        .expect("backup");
    let mode = std::fs::metadata(backups.as_path())
        .expect("meta")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    rt.block_on(db.close()).expect("close");
}

#[test]
fn every_stage_has_a_distinct_code_and_kind() {
    let stages = [
        (
            BackupStage::Database,
            "database",
            BackupFailureKind::Operation,
        ),
        (BackupStage::Clock, "clock", BackupFailureKind::Operation),
        (BackupStage::Writer, "writer", BackupFailureKind::Operation),
        (
            BackupStage::Directory,
            "directory",
            BackupFailureKind::Operation,
        ),
        (
            BackupStage::Prepare,
            "prepare",
            BackupFailureKind::Operation,
        ),
        (BackupStage::Open, "open", BackupFailureKind::Operation),
        (BackupStage::Copy, "copy", BackupFailureKind::Operation),
        (
            BackupStage::Journal,
            "journal",
            BackupFailureKind::Operation,
        ),
        (
            BackupStage::CipherIntegrity,
            "cipher_integrity",
            BackupFailureKind::Verification,
        ),
        (
            BackupStage::QuickCheck,
            "quick_check",
            BackupFailureKind::Verification,
        ),
        (
            BackupStage::AuditChain,
            "audit_chain",
            BackupFailureKind::Verification,
        ),
        (BackupStage::Close, "close", BackupFailureKind::Operation),
        (
            BackupStage::Cleanup,
            "cleanup",
            BackupFailureKind::Operation,
        ),
        (BackupStage::Rename, "rename", BackupFailureKind::Operation),
        (BackupStage::Prune, "prune", BackupFailureKind::Operation),
    ];
    for (stage, code, kind) in stages {
        assert_eq!(stage.code(), code);
        assert_eq!(stage.kind(), kind, "{code}");
    }
}

#[test]
fn every_cause_has_a_distinct_code() {
    let causes = [
        (BackupCause::Io(Some(2_i32)), "io-2"),
        (BackupCause::Io(None), "io"),
        (BackupCause::Sqlite(Some(26_i32)), "sqlite-26"),
        (BackupCause::Sqlite(None), "sqlite"),
        (
            BackupCause::Port(SystemFailure::PermissionDenied),
            "permission-denied",
        ),
        (
            BackupCause::Port(SystemFailure::Unavailable(RetryDelay::Unknown)),
            "unavailable",
        ),
        (
            BackupCause::Port(SystemFailure::InvalidData),
            "invalid-data",
        ),
        (
            BackupCause::Port(SystemFailure::RepositoryIntegrity),
            "repository-integrity",
        ),
        (
            BackupCause::Port(SystemFailure::SecretIntegrity),
            "secret-integrity",
        ),
        (BackupCause::Rejected, "rejected"),
    ];
    for (cause, code) in causes {
        assert_eq!(cause.code(), code);
    }
}
