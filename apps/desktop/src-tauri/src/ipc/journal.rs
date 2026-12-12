use std::fmt;
use std::sync::Arc;

use application::{
    ClassifiedError, Clock, JournalRepository, JournalWriteError, ReadJournal, SystemPortError,
    WriteJournalEntry,
};
use domain::{CalendarDate, JournalDay, JournalEntry, JournalText};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::briefing::kst_iso;
use super::error::{IpcError, IpcErrorKind};
use super::state::BoxFuture;

#[cfg(test)]
mod tests;

pub trait JournalSource: Send + Sync {
    fn days(&self) -> BoxFuture<'_, Result<Vec<JournalDay>, SystemPortError>>;
    fn write(&self, text: JournalText) -> BoxFuture<'_, Result<JournalEntry, JournalWriteError>>;
}

struct RepositoryJournal<R, C> {
    repository: Arc<R>,
    clock: Arc<C>,
}

impl<R: JournalRepository + 'static, C: Clock + 'static> JournalSource for RepositoryJournal<R, C> {
    fn days(&self) -> BoxFuture<'_, Result<Vec<JournalDay>, SystemPortError>> {
        Box::pin(async move { ReadJournal::new(self.repository.as_ref()).execute().await })
    }

    fn write(&self, text: JournalText) -> BoxFuture<'_, Result<JournalEntry, JournalWriteError>> {
        Box::pin(async move {
            WriteJournalEntry::new(self.repository.as_ref(), self.clock.as_ref())
                .execute(text)
                .await
        })
    }
}

#[derive(Clone)]
pub struct JournalIpcState(Arc<dyn JournalSource>);

impl fmt::Debug for JournalIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JournalIpcState")
    }
}

impl JournalIpcState {
    #[must_use]
    pub fn from_repository<R: JournalRepository + 'static, C: Clock + 'static>(
        repository: Arc<R>,
        clock: Arc<C>,
    ) -> Self {
        Self(Arc::new(RepositoryJournal { repository, clock }))
    }

    #[must_use]
    pub fn from_source(source: Arc<dyn JournalSource>) -> Self {
        Self(source)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
pub enum JournalScope {
    #[serde(rename = "recent")]
    Recent,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetJournalRequest {
    pub scope: JournalScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct AddJournalEntryRequest {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalEntry {
    pub id: String,
    pub text: String,
    pub written_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalDay {
    pub date: String,
    pub entries: Vec<UiJournalEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournal {
    pub as_of: Option<String>,
    pub days: Vec<UiJournalDay>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiJournalNote {
    pub date: String,
    pub written_at: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiJournal {
    pub last_written_at: Option<String>,
    pub notes: Vec<AiJournalNote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalWritten {
    pub date: String,
    pub entry: UiJournalEntry,
}

const fn error(kind: IpcErrorKind) -> IpcError {
    IpcError { kind }
}

fn storage(failure: &SystemPortError) -> IpcError {
    IpcError::from(failure.class())
}

fn date_iso(date: CalendarDate) -> String {
    format!(
        "{:04}-{:02}-{:02}T00:00:00+09:00",
        date.year().as_i32(),
        date.month().as_u8(),
        date.day().as_u8()
    )
}

fn to_entry(entry: &JournalEntry) -> Result<UiJournalEntry, IpcError> {
    Ok(UiJournalEntry {
        id: entry.id.as_u64().to_string(),
        text: entry.text.as_str().to_owned(),
        written_at: kst_iso(entry.written_at).ok_or(error(IpcErrorKind::Bug))?,
    })
}

pub(crate) fn to_journal(days: &[JournalDay]) -> Result<Vec<UiJournalDay>, IpcError> {
    days.iter()
        .map(|day| {
            Ok(UiJournalDay {
                date: date_iso(day.date),
                entries: day.entries.iter().map(to_entry).collect::<Result<_, _>>()?,
            })
        })
        .collect()
}

fn last_written_at(days: &[JournalDay]) -> Result<Option<String>, IpcError> {
    days.iter()
        .flat_map(|day| &day.entries)
        .map(|entry| entry.written_at)
        .max()
        .map(|written_at| kst_iso(written_at).ok_or(error(IpcErrorKind::Bug)))
        .transpose()
}

fn to_notes(days: &[JournalDay]) -> Result<Vec<AiJournalNote>, IpcError> {
    days.iter()
        .flat_map(|day| day.entries.iter().map(move |entry| (day.date, entry)))
        .map(|(date, entry)| {
            Ok(AiJournalNote {
                date: date_iso(date),
                written_at: kst_iso(entry.written_at).ok_or(error(IpcErrorKind::Bug))?,
                text: entry.text.as_str().to_owned(),
            })
        })
        .collect()
}

fn managed<R: Runtime>(app: &AppHandle<R>) -> Result<JournalIpcState, IpcError> {
    app.try_state::<JournalIpcState>()
        .map(|state| state.inner().clone())
        .ok_or(error(IpcErrorKind::NoData))
}

#[tauri::command]
#[specta::specta]
pub async fn get_journal<R: Runtime>(
    app: AppHandle<R>,
    request: GetJournalRequest,
) -> Result<UiJournal, IpcError> {
    match request.scope {
        JournalScope::Recent => {
            let state = managed(&app)?;
            let days = state.0.days().await.map_err(|failure| storage(&failure))?;
            Ok(UiJournal {
                as_of: last_written_at(&days)?,
                days: to_journal(&days)?,
            })
        }
    }
}

pub async fn get_journal_notes<R: Runtime>(
    app: AppHandle<R>,
    request: GetJournalRequest,
) -> Result<AiJournal, IpcError> {
    match request.scope {
        JournalScope::Recent => {
            let state = managed(&app)?;
            let days = state.0.days().await.map_err(|failure| storage(&failure))?;
            Ok(AiJournal {
                last_written_at: last_written_at(&days)?,
                notes: to_notes(&days)?,
            })
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn add_journal_entry<R: Runtime>(
    app: AppHandle<R>,
    request: AddJournalEntryRequest,
) -> Result<UiJournalWritten, IpcError> {
    let text =
        JournalText::try_new(&request.text).map_err(|_invalid| error(IpcErrorKind::UserFixable))?;
    let state = managed(&app)?;
    let entry = state.0.write(text).await.map_err(|failure| match failure {
        JournalWriteError::Time(_time) => error(IpcErrorKind::Bug),
        JournalWriteError::Storage(system) => storage(&system),
    })?;
    Ok(UiJournalWritten {
        date: date_iso(entry.date),
        entry: to_entry(&entry)?,
    })
}
