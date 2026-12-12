use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use application::{
    DiagnosticEvent, DiagnosticText, JobDiagnosis, JobRunNote, RetryDelay, SystemFailure,
    SystemPort, SystemPortError,
};
use tauri::{AppHandle, Manager, Runtime};

use crate::ipc::journal::{UiJournalDay, UiJournalEntry, mirror_days};
use crate::platform::rule_signal_export::{
    ensure_ancestor_exists, ensure_single_private_dir, map_io_error, write_atomic_private,
};

#[cfg(test)]
mod tests;

pub const JOURNAL_FOLDER: &str = "journal";
const NEVER_INDEX: &str = ".metadata_never_index";
const OPEN_COMMAND: &str = "/usr/bin/open";
const NOTICE: &str = "앱이 투자 일지를 저장할 때마다 다시 쓰는 읽기 전용 사본입니다. 여기서 고쳐도 다음 저장 때 덮어씁니다.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalWindow {
    Complete,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MirrorTally {
    pub written: usize,
    pub removed: usize,
}

pub trait FolderOpener: Send + Sync {
    fn open(&self, dir: &Path) -> Result<(), SystemPortError>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MacFolderOpener;

const fn launch_failed() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    )
}

impl FolderOpener for MacFolderOpener {
    fn open(&self, dir: &Path) -> Result<(), SystemPortError> {
        let status = std::process::Command::new(OPEN_COMMAND)
            .arg(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|error| map_io_error(&error))?;
        if status.success() {
            Ok(())
        } else {
            Err(launch_failed())
        }
    }
}

struct MirrorParts {
    dir: PathBuf,
    opener: Arc<dyn FolderOpener>,
    gate: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
pub struct JournalMirror(Arc<MirrorParts>);

impl fmt::Debug for JournalMirror {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JournalMirror")
            .field("dir", &self.0.dir)
            .finish_non_exhaustive()
    }
}

#[must_use]
pub fn journal_folder(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(JOURNAL_FOLDER)
}

fn prepare(dir: &Path) -> Result<(), SystemPortError> {
    if let Some(parent) = dir.parent() {
        ensure_ancestor_exists(parent)?;
    }
    ensure_single_private_dir(dir)?;
    match fs::symlink_metadata(dir.join(NEVER_INDEX)) {
        Ok(_found) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            write_atomic_private(dir, NEVER_INDEX, &[]).map(|_path| ())
        }
        Err(error) => Err(map_io_error(&error)),
    }
}

fn clock_of(iso: &str) -> Option<&str> {
    iso.get(11..16)
}

fn render_entry(out: &mut String, entry: &UiJournalEntry) -> Option<()> {
    out.push_str("\n## ");
    out.push_str(clock_of(&entry.written_at)?);
    out.push_str("\n\n");
    out.push_str(&entry.text);
    out.push('\n');
    if !entry.symbols.is_empty() {
        let names: Vec<String> = entry
            .symbols
            .iter()
            .map(|linked| format!("{}({})", linked.name, linked.symbol))
            .collect();
        out.push_str("\n종목: ");
        out.push_str(&names.join(", "));
        out.push('\n');
    }
    for review in &entry.reviews {
        out.push_str("\n### AI 리뷰 (");
        out.push_str(clock_of(&review.written_at)?);
        out.push_str(")\n\n");
        out.push_str(&review.text);
        out.push('\n');
    }
    Some(())
}

#[must_use]
pub fn render_day(day: &UiJournalDay) -> Option<(String, String)> {
    let date = day.date.get(..10)?;
    let mut out = format!("# {date} 투자 일지\n\n> {NOTICE}\n");
    for entry in &day.entries {
        render_entry(&mut out, entry)?;
    }
    Some((format!("{date}.md"), out))
}

fn is_day_file(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 13
        && bytes.get(10..) == Some(b".md".as_slice())
        && bytes.iter().take(10).enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

fn same_content(path: &Path, content: &str) -> bool {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            fs::read(path).is_ok_and(|existing| existing == content.as_bytes())
        }
        Ok(_) | Err(_) => false,
    }
}

pub fn reconcile(
    dir: &Path,
    files: &[(String, String)],
    window: JournalWindow,
) -> Result<MirrorTally, SystemPortError> {
    prepare(dir)?;
    let frozen_from = match window {
        JournalWindow::Complete => None,
        JournalWindow::Full => files.last().map(|(name, _content)| name.clone()),
    };
    let mut tally = MirrorTally::default();
    for (name, content) in files {
        if frozen_from.as_ref() == Some(name) || same_content(&dir.join(name), content) {
            continue;
        }
        write_atomic_private(dir, name, content.as_bytes())?;
        tally.written = tally.written.saturating_add(1);
    }
    let kept: BTreeSet<&str> = files.iter().map(|(name, _content)| name.as_str()).collect();
    let listing = fs::read_dir(dir).map_err(|error| map_io_error(&error))?;
    for listed in listing {
        let found = listed.map_err(|error| map_io_error(&error))?;
        let name = found.file_name().to_string_lossy().into_owned();
        let stale = is_day_file(&name)
            && !kept.contains(name.as_str())
            && frozen_from
                .as_ref()
                .is_none_or(|oldest| name.as_str() > oldest.as_str());
        if stale {
            fs::remove_file(found.path()).map_err(|error| map_io_error(&error))?;
            tally.removed = tally.removed.saturating_add(1);
        }
    }
    Ok(tally)
}

fn blocking_failed() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    )
}

impl JournalMirror {
    #[must_use]
    pub fn new(dir: PathBuf, opener: Arc<dyn FolderOpener>) -> Self {
        Self(Arc::new(MirrorParts {
            dir,
            opener,
            gate: tokio::sync::Mutex::new(()),
        }))
    }

    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.0.dir
    }

    pub async fn open(&self) -> Result<(), SystemPortError> {
        let parts = Arc::clone(&self.0);
        tauri::async_runtime::spawn_blocking(move || {
            prepare(&parts.dir)?;
            parts.opener.open(&parts.dir)
        })
        .await
        .map_err(|_error| blocking_failed())?
    }

    pub async fn sync<R: Runtime>(
        &self,
        app: &AppHandle<R>,
    ) -> Result<MirrorTally, SystemPortError> {
        let _turn = self.0.gate.lock().await;
        let (days, window) = mirror_days(app).await.map_err(|_error| blocking_failed())?;
        let files: Vec<(String, String)> = days.iter().filter_map(render_day).collect();
        if files.len() != days.len() {
            return Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData,
            ));
        }
        let dir = self.0.dir.clone();
        tauri::async_runtime::spawn_blocking(move || reconcile(&dir, &files, window))
            .await
            .map_err(|_error| blocking_failed())?
    }
}

fn record_failure(failure: &SystemPortError) {
    crate::diagnostics_log::record(&DiagnosticEvent::Job(JobDiagnosis {
        job: DiagnosticText::new("journal_mirror"),
        note: JobRunNote::Failed(DiagnosticText::new(&format!("{failure:?}"))),
    }));
}

pub fn refresh<R: Runtime>(app: &AppHandle<R>) {
    let Some(mirror) = app
        .try_state::<JournalMirror>()
        .map(|state| state.inner().clone())
    else {
        return;
    };
    let handle = app.clone();
    let _task = tauri::async_runtime::spawn(async move {
        if let Err(failure) = mirror.sync(&handle).await {
            record_failure(&failure);
        }
    });
}
