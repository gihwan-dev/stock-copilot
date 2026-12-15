use std::fmt;
use std::fs::Permissions;
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

pub const APP_DATA_DIR_NAME: &str = "dev.stockcopilot.desktop";
pub const LOCK_FILE_NAME: &str = "toss-token.lock";
pub const DESKTOP_RUNNING_CONTENT: &str = "version=1\nowner=desktop-app\nstate=running\n";
pub const DESKTOP_STOPPED_CONTENT: &str = "version=1\nowner=desktop-app\nstate=stopped\n";
pub const SMOKE_RUNNING_CONTENT: &str = "version=1\nowner=toss-smoke\nstate=running\n";
pub const SMOKE_STOPPED_CONTENT: &str = "version=1\nowner=toss-smoke\nstate=stopped\n";

const DIR_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;
const READ_LIMIT: u64 = 257;
const MAX_CONTENT_BYTES: usize = 256;

#[must_use]
pub fn default_lock_path(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Application Support")
        .join(APP_DATA_DIR_NAME)
        .join(LOCK_FILE_NAME)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppStopConfirmation {
    NotProvided,
    Confirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockRefusal {
    Busy,
    RunningMarker,
    UnsafePath,
    Unreadable,
    Unconfirmed,
}

impl fmt::Display for LockRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Busy => {
                "앱 또는 toss-smoke가 토스 토큰 잠금을 잡고 있습니다. 그쪽이 끝난 뒤 다시 실행하세요. 토스에 요청하지 않았습니다."
            }
            Self::RunningMarker => {
                "토큰 잠금 파일에 앱 실행 중 표시가 있습니다. 앱이 켜져 있으면 끈 뒤 다시 실행하세요. 앱이 완전히 꺼져 있는데도 표시가 남아 있으면 잠금 파일을 지우고 --app-stopped를 붙여 다시 실행하세요. 토스에 요청하지 않았습니다."
            }
            Self::UnsafePath => {
                "토큰 잠금 파일 또는 상위 폴더가 링크이거나 이 앱의 잠금 파일 형식이 아닙니다(비정상 종료로 남은 0바이트·손상 잠금 파일 포함). 기존 파일을 보호하려고 중단했습니다. 앱이 완전히 꺼져 있고 그 경로가 이 앱의 빈 잠금 파일이면 지우고 --app-stopped를 붙여 다시 실행하세요. 토스에 요청하지 않았습니다."
            }
            Self::Unreadable => {
                "토큰 잠금 파일을 열거나 잠그지 못했습니다. 토스에 요청하지 않았습니다."
            }
            Self::Unconfirmed => {
                "잠금 파일로 앱이 꺼진 것을 확인할 수 없습니다. 앱을 완전히 끈 뒤 --app-stopped를 붙여 다시 실행하세요. 토스에 요청하지 않았습니다."
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    DesktopStopped,
    Confirmed,
}

#[derive(Debug)]
pub struct TokenLock {
    file: File,
    hold: Hold,
}

impl TokenLock {
    #[must_use]
    pub const fn file(&self) -> &File {
        &self.file
    }
}

impl Drop for TokenLock {
    fn drop(&mut self) {
        match self.hold {
            Hold::Confirmed => match rewrite(&mut self.file, SMOKE_STOPPED_CONTENT) {
                Ok(()) | Err(_) => {}
            },
            Hold::DesktopStopped => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    DesktopStopped,
    Overwritable,
    DesktopRunning,
    Unrecognized,
}

fn parent_of(path: &Path) -> Result<&Path, LockRefusal> {
    let named = match path.components().next_back() {
        Some(Component::Normal(_)) => Some(()),
        Some(
            Component::Prefix(_) | Component::RootDir | Component::CurDir | Component::ParentDir,
        )
        | None => None,
    };
    let parent = path
        .parent()
        .filter(|parent| named.is_some() && !parent.as_os_str().is_empty())
        .ok_or(LockRefusal::UnsafePath)?;
    Ok(parent)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    Present,
    Missing,
}

fn presence(path: &Path) -> Result<Presence, LockRefusal> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(Presence::Present),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Presence::Missing),
        Err(_) => Err(LockRefusal::Unreadable),
    }
}

fn check_parent(parent: &Path) -> Result<(), LockRefusal> {
    let metadata = fs::symlink_metadata(parent).map_err(|_error| LockRefusal::Unreadable)?;
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        Ok(())
    } else {
        Err(LockRefusal::UnsafePath)
    }
}

fn confirmed(confirmation: AppStopConfirmation) -> Result<(), LockRefusal> {
    match confirmation {
        AppStopConfirmation::Confirmed => Ok(()),
        AppStopConfirmation::NotProvided => Err(LockRefusal::Unconfirmed),
    }
}

fn open_existing(path: &Path) -> Result<File, LockRefusal> {
    let link = fs::symlink_metadata(path).map_err(|_error| LockRefusal::Unreadable)?;
    if link.file_type().is_symlink() || !link.is_file() || link.nlink() != 1 {
        return Err(LockRefusal::UnsafePath);
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|_error| LockRefusal::Unreadable)?;
    let opened = file.metadata().map_err(|_error| LockRefusal::Unreadable)?;
    if !opened.is_file()
        || opened.nlink() != 1
        || opened.ino() != link.ino()
        || opened.dev() != link.dev()
    {
        return Err(LockRefusal::UnsafePath);
    }
    Ok(file)
}

fn try_hold(file: &File) -> Result<(), LockRefusal> {
    match file.try_lock() {
        Ok(()) => Ok(()),
        Err(TryLockError::WouldBlock) => Err(LockRefusal::Busy),
        Err(TryLockError::Error(_)) => Err(LockRefusal::Unreadable),
    }
}

fn classify(file: &mut File) -> Result<Content, LockRefusal> {
    file.seek(SeekFrom::Start(0))
        .map_err(|_error| LockRefusal::Unreadable)?;
    let mut raw = Vec::new();
    file.take(READ_LIMIT)
        .read_to_end(&mut raw)
        .map_err(|_error| LockRefusal::Unreadable)?;
    let text = std::str::from_utf8(&raw)
        .ok()
        .filter(|_text| raw.len() <= MAX_CONTENT_BYTES);
    Ok(match text {
        Some(DESKTOP_STOPPED_CONTENT) => Content::DesktopStopped,
        Some(SMOKE_STOPPED_CONTENT | SMOKE_RUNNING_CONTENT) => Content::Overwritable,
        Some(DESKTOP_RUNNING_CONTENT) => Content::DesktopRunning,
        Some(_) | None => Content::Unrecognized,
    })
}

fn rewrite(file: &mut File, content: &str) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    file.write_all(content.as_bytes())?;
    file.set_len(u64::try_from(content.len()).map_err(io::Error::other)?)?;
    file.sync_data()
}

fn tighten(path: &Path, mode: u32) -> Result<(), LockRefusal> {
    let metadata = fs::symlink_metadata(path).map_err(|_error| LockRefusal::Unreadable)?;
    if metadata.file_type().is_symlink() {
        return Err(LockRefusal::UnsafePath);
    }
    if metadata.permissions().mode() & 0o777 != mode {
        fs::set_permissions(path, Permissions::from_mode(mode))
            .map_err(|_error| LockRefusal::Unreadable)?;
    }
    Ok(())
}

fn lock_existing(
    parent: &Path,
    path: &Path,
    confirmation: AppStopConfirmation,
) -> Result<TokenLock, LockRefusal> {
    let mut file = open_existing(path)?;
    try_hold(&file)?;
    match classify(&mut file)? {
        Content::DesktopStopped => {
            tighten(parent, DIR_MODE)?;
            Ok(TokenLock {
                file,
                hold: Hold::DesktopStopped,
            })
        }
        Content::Overwritable => {
            confirmed(confirmation)?;
            tighten(parent, DIR_MODE)?;
            file.set_permissions(Permissions::from_mode(FILE_MODE))
                .map_err(|_error| LockRefusal::Unreadable)?;
            rewrite(&mut file, SMOKE_RUNNING_CONTENT).map_err(|_error| LockRefusal::Unreadable)?;
            Ok(TokenLock {
                file,
                hold: Hold::Confirmed,
            })
        }
        Content::DesktopRunning => Err(LockRefusal::RunningMarker),
        Content::Unrecognized => Err(LockRefusal::UnsafePath),
    }
}

fn staged_name(path: &Path) -> Result<PathBuf, LockRefusal> {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or(LockRefusal::UnsafePath)?;
    Ok(path.with_file_name(format!(".{name}.{}.new", std::process::id())))
}

fn place_stopped(path: &Path) -> Result<(), LockRefusal> {
    let staged = staged_name(path)?;
    match fs::remove_file(&staged) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(LockRefusal::Unreadable),
    }
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .open(&staged)
        .and_then(|mut file| {
            file.write_all(SMOKE_STOPPED_CONTENT.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::hard_link(&staged, path));
    let cleaned = fs::remove_file(&staged);
    match (written, cleaned) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), _) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        (Err(_) | Ok(()), _) => Err(LockRefusal::Unreadable),
    }
}

fn create_new(
    parent: &Path,
    path: &Path,
    confirmation: AppStopConfirmation,
) -> Result<TokenLock, LockRefusal> {
    confirmed(confirmation)?;
    place_stopped(path)?;
    lock_existing(parent, path, confirmation)
}

pub fn acquire(path: &Path, confirmation: AppStopConfirmation) -> Result<TokenLock, LockRefusal> {
    let parent = parent_of(path)?;
    match presence(parent)? {
        Presence::Missing => {
            confirmed(confirmation)?;
            DirBuilder::new()
                .mode(DIR_MODE)
                .create(parent)
                .map_err(|_error| LockRefusal::Unreadable)?;
        }
        Presence::Present => {}
    }
    check_parent(parent)?;
    match presence(path)? {
        Presence::Present => lock_existing(parent, path, confirmation),
        Presence::Missing => create_new(parent, path, confirmation),
    }
}
