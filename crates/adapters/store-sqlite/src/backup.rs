use crate::{Database, DatabasePath, connection, failure, sql};
use application::{AuditIntegrity, RestoreOutcome, SecretValue, SystemFailure, SystemPortError};
use domain::{CalendarDate, CalendarYear, DayNumber, MonthNumber};
use rusqlite::Connection;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const KEEP_DAYS: i64 = 7;
const SUFFIX: &str = ".db";
const TEMPORARY: &str = ".db.tmp";
const PAGES_PER_STEP: i32 = 256;
const DIRECTORY_MODE: u32 = 0o700;

#[derive(Debug, Clone)]
pub struct BackupDirectory(PathBuf);

impl BackupDirectory {
    #[must_use]
    pub const fn new(path: PathBuf) -> Self {
        Self(path)
    }

    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    fn file(&self, date: CalendarDate, suffix: &str) -> PathBuf {
        self.0
            .join([date_name(date), String::from(suffix)].concat())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupOutcome {
    Created,
    AlreadyCreated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupStage {
    Database,
    Clock,
    Writer,
    Directory,
    Prepare,
    Open,
    Copy,
    Journal,
    CipherIntegrity,
    QuickCheck,
    AuditChain,
    Close,
    Cleanup,
    Rename,
    Prune,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupFailureKind {
    Verification,
    Operation,
}

impl BackupStage {
    pub(crate) const fn kind(self) -> BackupFailureKind {
        match self {
            Self::CipherIntegrity | Self::QuickCheck | Self::AuditChain => {
                BackupFailureKind::Verification
            }
            Self::Database
            | Self::Clock
            | Self::Writer
            | Self::Directory
            | Self::Prepare
            | Self::Open
            | Self::Copy
            | Self::Journal
            | Self::Close
            | Self::Cleanup
            | Self::Rename
            | Self::Prune => BackupFailureKind::Operation,
        }
    }

    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::Database => "database",
            Self::Clock => "clock",
            Self::Writer => "writer",
            Self::Directory => "directory",
            Self::Prepare => "prepare",
            Self::Open => "open",
            Self::Copy => "copy",
            Self::Journal => "journal",
            Self::CipherIntegrity => "cipher_integrity",
            Self::QuickCheck => "quick_check",
            Self::AuditChain => "audit_chain",
            Self::Close => "close",
            Self::Cleanup => "cleanup",
            Self::Rename => "rename",
            Self::Prune => "prune",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupCause {
    Io(Option<i32>),
    Sqlite(Option<i32>),
    Port(SystemFailure),
    Rejected,
}

impl BackupCause {
    pub(crate) fn code(self) -> String {
        match self {
            Self::Io(Some(errno)) => ["io-", &errno.to_string()].concat(),
            Self::Io(None) => String::from("io"),
            Self::Sqlite(Some(code)) => ["sqlite-", &code.to_string()].concat(),
            Self::Sqlite(None) => String::from("sqlite"),
            Self::Port(SystemFailure::PermissionDenied) => String::from("permission-denied"),
            Self::Port(SystemFailure::Unavailable(_)) => String::from("unavailable"),
            Self::Port(SystemFailure::InvalidData) => String::from("invalid-data"),
            Self::Port(SystemFailure::RepositoryIntegrity) => String::from("repository-integrity"),
            Self::Port(SystemFailure::SecretIntegrity) => String::from("secret-integrity"),
            Self::Rejected => String::from("rejected"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupFailure {
    stage: BackupStage,
    cause: BackupCause,
    error: SystemPortError,
}

impl BackupFailure {
    const fn rejected(stage: BackupStage) -> Self {
        Self {
            stage,
            cause: BackupCause::Rejected,
            error: failure::integrity(),
        }
    }

    fn io(stage: BackupStage, error: &std::io::Error) -> Self {
        Self {
            stage,
            cause: BackupCause::Io(error.raw_os_error()),
            error: failure::io(error),
        }
    }

    fn sqlite(stage: BackupStage, error: &rusqlite::Error) -> Self {
        Self {
            stage,
            cause: BackupCause::Sqlite(error.sqlite_error().map(|cause| cause.extended_code)),
            error: failure::sqlite(error),
        }
    }

    const fn port(stage: BackupStage, error: SystemPortError) -> Self {
        Self {
            stage,
            cause: BackupCause::Port(error.failure()),
            error,
        }
    }

    pub(crate) const fn unopened(error: SystemPortError) -> Self {
        Self::port(BackupStage::Database, error)
    }

    #[must_use]
    pub const fn stage(self) -> BackupStage {
        self.stage
    }

    #[must_use]
    pub const fn cause(self) -> BackupCause {
        self.cause
    }

    #[must_use]
    pub const fn kind(self) -> BackupFailureKind {
        self.stage.kind()
    }

    pub fn by_kind<T>(self, verification: T, operation: T) -> T {
        match self.kind() {
            BackupFailureKind::Verification => verification,
            BackupFailureKind::Operation => operation,
        }
    }

    #[must_use]
    pub const fn error(self) -> SystemPortError {
        self.error
    }

    #[must_use]
    pub fn code(self) -> String {
        [self.stage.code(), ":", &self.cause.code()].concat()
    }
}

fn date_name(date: CalendarDate) -> String {
    let month = *date.month().as_u8();
    let day = *date.day().as_u8();
    [
        date.year().as_i32().to_string(),
        String::from(if month < 10 { "-0" } else { "-" }),
        month.to_string(),
        String::from(if day < 10 { "-0" } else { "-" }),
        day.to_string(),
    ]
    .concat()
}

fn parse_name(name: &str) -> Option<CalendarDate> {
    let stem = name.strip_suffix(SUFFIX)?;
    let mut parts = stem.split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u8>().ok()?;
    let day = parts.next()?.parse::<u8>().ok()?;
    if parts.next().is_some() || stem.len() != 10 {
        return None;
    }
    let date = CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .ok()?;
    (date_name(date) == stem).then_some(date)
}

fn inspect(connection: &Connection) -> Result<(), BackupFailure> {
    let cipher_failed = connection
        .prepare(sql::CIPHER_INTEGRITY)
        .and_then(|mut cipher| cipher.query([])?.next().map(|row| row.is_some()))
        .map_err(|error| BackupFailure::sqlite(BackupStage::CipherIntegrity, &error))?;
    if cipher_failed {
        return Err(BackupFailure::rejected(BackupStage::CipherIntegrity));
    }
    let quick: String = connection
        .query_row(sql::QUICK_CHECK, [], |row| row.get(0))
        .map_err(|error| BackupFailure::sqlite(BackupStage::QuickCheck, &error))?;
    if quick != "ok" {
        return Err(BackupFailure::rejected(BackupStage::QuickCheck));
    }
    match crate::audit::verify_chain(connection)
        .map_err(|error| BackupFailure::sqlite(BackupStage::AuditChain, &error))?
    {
        AuditIntegrity::Verified => Ok(()),
        AuditIntegrity::Tampered => Err(BackupFailure::rejected(BackupStage::AuditChain)),
    }
}

fn open_keyed(path: &Path, key: &SecretValue) -> Result<Connection, SystemPortError> {
    let connection = Connection::open(path).map_err(|error| failure::sqlite(&error))?;
    connection::apply_key(&connection, key)?;
    Ok(connection)
}

fn verify_file(path: &Path, key: &SecretValue) -> Result<AuditIntegrity, SystemPortError> {
    let connection = open_keyed(path, key)?;
    let result = inspect(&connection);
    connection
        .close()
        .map_err(|(_connection, error)| failure::sqlite(&error))?;
    Ok(match result {
        Ok(()) => AuditIntegrity::Verified,
        Err(_failure) => AuditIntegrity::Tampered,
    })
}

fn ensure_directory(directory: &BackupDirectory) -> Result<(), BackupFailure> {
    let path = directory.as_path();
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(missing) if missing.kind() == std::io::ErrorKind::NotFound => {
            return std::fs::DirBuilder::new()
                .recursive(true)
                .mode(DIRECTORY_MODE)
                .create(path)
                .map_err(|error| BackupFailure::io(BackupStage::Directory, &error));
        }
        Err(error) => return Err(BackupFailure::io(BackupStage::Directory, &error)),
    };
    if !metadata.file_type().is_dir() {
        return Err(BackupFailure::rejected(BackupStage::Directory));
    }
    if metadata.permissions().mode() & 0o777 == DIRECTORY_MODE {
        return Ok(());
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(DIRECTORY_MODE))
        .map_err(|error| BackupFailure::io(BackupStage::Directory, &error))
}

fn create_target(path: &Path) -> Result<(), BackupFailure> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map(|_file| ())
        .map_err(|error| BackupFailure::io(BackupStage::Prepare, &error))
}

fn remove_if_present(path: &Path) -> Result<(), SystemPortError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(failure::io(&error)),
    }
}

fn copy_into(source: &Connection, target: &Path, key: &SecretValue) -> Result<(), BackupFailure> {
    let mut destination =
        open_keyed(target, key).map_err(|error| BackupFailure::port(BackupStage::Open, error))?;
    let copied = rusqlite::backup::Backup::new(source, &mut destination)
        .and_then(|backup| {
            backup.run_to_completion(PAGES_PER_STEP, std::time::Duration::ZERO, None)
        })
        .map_err(|error| BackupFailure::sqlite(BackupStage::Copy, &error))
        .and_then(|()| {
            destination
                .query_row(sql::SET_JOURNAL_DELETE, [], |row| row.get::<_, String>(0))
                .map(|_mode| ())
                .map_err(|error| BackupFailure::sqlite(BackupStage::Journal, &error))
        })
        .and_then(|()| inspect(&destination));
    let closed = destination
        .close()
        .map_err(|(_connection, error)| BackupFailure::sqlite(BackupStage::Close, &error));
    copied.and(closed)
}

fn prune(directory: &BackupDirectory, today: CalendarDate) -> Result<(), BackupFailure> {
    prune_old(directory, today).map_err(|error| BackupFailure::port(BackupStage::Prune, error))
}

fn prune_old(directory: &BackupDirectory, today: CalendarDate) -> Result<(), SystemPortError> {
    let entries = std::fs::read_dir(directory.as_path()).map_err(|error| failure::io(&error))?;
    for listed in entries {
        let entry = listed.map_err(|error| failure::io(&error))?;
        let name = entry.file_name();
        let Some(date) = name.to_str().and_then(parse_name) else {
            continue;
        };
        let age = date
            .days_until(today)
            .map_err(|_error| failure::integrity())?;
        if *age.as_i64() >= KEEP_DAYS {
            remove_if_present(&entry.path())?;
        }
    }
    Ok(())
}

fn clean_up(path: &Path) -> Result<(), BackupFailure> {
    remove_if_present(path).map_err(|error| BackupFailure::port(BackupStage::Cleanup, error))
}

fn backup_today(
    source: &Connection,
    directory: &BackupDirectory,
    key: &SecretValue,
    today: CalendarDate,
) -> Result<BackupOutcome, BackupFailure> {
    ensure_directory(directory)?;
    let finished = directory.file(today, SUFFIX);
    if finished.exists() {
        prune(directory, today)?;
        return Ok(BackupOutcome::AlreadyCreated);
    }
    let temporary = directory.file(today, TEMPORARY);
    clean_up(&temporary)?;
    create_target(&temporary)?;
    if let Err(failure) = copy_into(source, &temporary, key) {
        clean_up(&temporary)?;
        return Err(failure);
    }
    std::fs::rename(&temporary, &finished)
        .map_err(|error| BackupFailure::io(BackupStage::Rename, &error))?;
    prune(directory, today)?;
    Ok(BackupOutcome::Created)
}

fn newest_verified(
    directory: &BackupDirectory,
    key: &SecretValue,
) -> Result<Option<(CalendarDate, PathBuf)>, SystemPortError> {
    let entries = match std::fs::read_dir(directory.as_path()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failure::io(&error)),
    };
    let mut candidates = Vec::new();
    for listed in entries {
        let entry = listed.map_err(|error| failure::io(&error))?;
        if let Some(date) = entry.file_name().to_str().and_then(parse_name) {
            candidates.push((date, entry.path()));
        }
    }
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.0));
    for (date, path) in candidates {
        if verify_file(&path, key) == Ok(AuditIntegrity::Verified) {
            return Ok(Some((date, path)));
        }
    }
    Ok(None)
}

fn set_aside(path: &DatabasePath, today: CalendarDate) -> Result<(), SystemPortError> {
    let mut aside_name = path.as_path().as_os_str().to_owned();
    aside_name.push(".replaced-");
    aside_name.push(date_name(today));
    let aside = PathBuf::from(aside_name);
    remove_if_present(&aside)?;
    std::fs::rename(path.as_path(), &aside).map_err(|error| failure::io(&error))?;
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = path.as_path().as_os_str().to_owned();
        sidecar.push(suffix);
        remove_if_present(Path::new(&sidecar))?;
    }
    Ok(())
}

fn today_in_korea(clock: &dyn application::Clock) -> Result<CalendarDate, SystemPortError> {
    clock
        .now()
        .date_at_offset(domain::OffsetSeconds::new(32_400))
        .map_err(|_error| failure::integrity())
}

pub async fn create_backup(
    database: &Database,
    directory: &BackupDirectory,
    key: &SecretValue,
    clock: &dyn application::Clock,
) -> Result<BackupOutcome, BackupFailure> {
    let today =
        today_in_korea(clock).map_err(|error| BackupFailure::port(BackupStage::Clock, error))?;
    let owned_directory = directory.clone();
    let owned_key = SecretValue::new(key.as_exposed_secret().to_vec());
    database
        .writer
        .execute_connection(move |connection| {
            Ok(backup_today(
                connection,
                &owned_directory,
                &owned_key,
                today,
            ))
        })
        .await
        .map_err(|error| BackupFailure::port(BackupStage::Writer, error))?
}

pub async fn restore_latest_backup(
    database: Database,
    path: &DatabasePath,
    directory: &BackupDirectory,
    key: &SecretValue,
    clock: &dyn application::Clock,
) -> Result<(Database, RestoreOutcome), SystemPortError> {
    let today = today_in_korea(clock)?;
    database.close().await?;
    let outcome = match newest_verified(directory, key)? {
        Some((date, backup)) => {
            set_aside(path, today)?;
            std::fs::copy(&backup, path.as_path()).map_err(|error| failure::io(&error))?;
            RestoreOutcome::Restored(date)
        }
        None => RestoreOutcome::NoVerifiedBackup,
    };
    Ok((Database::open(path, key, clock)?, outcome))
}
