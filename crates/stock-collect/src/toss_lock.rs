use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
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
pub enum LockRefusal {
    Busy,
    RunningMarker,
    UnsafePath,
    Unreadable,
}

impl fmt::Display for LockRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Busy => {
                "앱 또는 toss-smoke가 토스 토큰 잠금을 잡고 있습니다. 그쪽이 끝난 뒤 다시 실행하세요. 토스에 요청하지 않았습니다."
            }
            Self::RunningMarker => {
                "토큰 잠금 파일에 실행 중 표시가 남아 있습니다(앱이나 toss-smoke가 비정상 종료했을 수 있습니다). 앱이 완전히 꺼졌는지 확인하고 toss-smoke로 잠금을 정리한 뒤 다시 실행하세요. 토스에 요청하지 않았습니다."
            }
            Self::UnsafePath => {
                "토큰 잠금 파일 또는 상위 폴더가 링크이거나 알아볼 수 없는 내용입니다. 기존 파일을 보호하려고 중단했습니다. 토스에 요청하지 않았습니다."
            }
            Self::Unreadable => {
                "토큰 잠금 파일을 열거나 잠그지 못했습니다. 토스에 요청하지 않았습니다."
            }
        })
    }
}

#[derive(Debug)]
pub struct TokenLock {
    file: File,
}

impl TokenLock {
    #[must_use]
    pub const fn file(&self) -> &File {
        &self.file
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Created,
    Found,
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

fn ensure_parent(parent: &Path) -> Result<(), LockRefusal> {
    match fs::symlink_metadata(parent) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(LockRefusal::UnsafePath),
        Err(error) if error.kind() == io::ErrorKind::NotFound => DirBuilder::new()
            .mode(DIR_MODE)
            .create(parent)
            .map_err(|_error| LockRefusal::Unreadable),
        Err(_) => Err(LockRefusal::Unreadable),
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

fn open_lock(path: &Path) -> Result<(File, Origin), LockRefusal> {
    match OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .open(path)
    {
        Ok(file) => Ok((file, Origin::Created)),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            open_existing(path).map(|file| (file, Origin::Found))
        }
        Err(_) => Err(LockRefusal::Unreadable),
    }
}

fn content(file: &mut File) -> Result<Vec<u8>, LockRefusal> {
    file.seek(SeekFrom::Start(0))
        .map_err(|_error| LockRefusal::Unreadable)?;
    let mut raw = Vec::new();
    file.take(READ_LIMIT)
        .read_to_end(&mut raw)
        .map_err(|_error| LockRefusal::Unreadable)?;
    Ok(raw)
}

fn mark_stopped(file: &mut File) -> io::Result<()> {
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(SMOKE_STOPPED_CONTENT.as_bytes())?;
    file.sync_data()
}

fn judge(file: &mut File, origin: Origin) -> Result<(), LockRefusal> {
    let raw = content(file)?;
    if raw.is_empty() && origin == Origin::Created {
        return mark_stopped(file).map_err(|_error| LockRefusal::Unreadable);
    }
    let text = std::str::from_utf8(&raw)
        .ok()
        .filter(|_text| raw.len() <= MAX_CONTENT_BYTES)
        .ok_or(LockRefusal::UnsafePath)?;
    if text == DESKTOP_STOPPED_CONTENT || text == SMOKE_STOPPED_CONTENT {
        Ok(())
    } else if text == DESKTOP_RUNNING_CONTENT || text == SMOKE_RUNNING_CONTENT {
        Err(LockRefusal::RunningMarker)
    } else {
        Err(LockRefusal::UnsafePath)
    }
}

pub fn acquire(path: &Path) -> Result<TokenLock, LockRefusal> {
    let parent = parent_of(path)?;
    ensure_parent(parent)?;
    let (mut file, origin) = open_lock(path)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(LockRefusal::Busy),
        Err(TryLockError::Error(_)) => return Err(LockRefusal::Unreadable),
    }
    judge(&mut file, origin)?;
    Ok(TokenLock { file })
}
