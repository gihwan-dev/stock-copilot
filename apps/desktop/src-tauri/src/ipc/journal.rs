use std::fmt;
use std::sync::{Arc, RwLock};

use application::{
    ClassifiedError, Clock, JournalReadLimit, JournalRemoval, JournalRemovalRepository,
    JournalRepository, JournalReviewError, JournalReviewRepository, JournalWriteError, ReadJournal,
    ReadJournalReviews, RemoveJournalEntry, SystemPortError, WriteJournalEntry, WriteJournalReview,
};
use domain::{
    CalendarDate, JournalDay, JournalEntry, JournalEntryId, JournalReview, JournalSymbol,
    JournalSymbolBook, JournalText, KnownMarket, ListingStatus,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::briefing::kst_iso;
use super::error::{IpcError, IpcErrorKind};
use super::state::BoxFuture;
use crate::holdings_link::InstrumentDirectory;
use crate::journal_mirror::{self, JournalMirror, JournalWindow};

#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod tests;

pub trait JournalSource: Send + Sync {
    fn days(&self) -> BoxFuture<'_, Result<Vec<JournalDay>, SystemPortError>>;
    fn write(&self, text: JournalText) -> BoxFuture<'_, Result<JournalEntry, JournalWriteError>>;
    fn reviews(&self) -> BoxFuture<'_, Result<Vec<JournalReview>, SystemPortError>>;
    fn review(
        &self,
        entry: JournalEntryId,
        text: JournalText,
    ) -> BoxFuture<'_, Result<JournalReview, JournalReviewError>>;
    fn remove(
        &self,
        entry: JournalEntryId,
    ) -> BoxFuture<'_, Result<JournalRemoval, SystemPortError>>;
}

struct RepositoryJournal<R, C> {
    repository: Arc<R>,
    clock: Arc<C>,
}

impl<
    R: JournalRepository + JournalReviewRepository + JournalRemovalRepository + 'static,
    C: Clock + 'static,
> JournalSource for RepositoryJournal<R, C>
{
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

    fn reviews(&self) -> BoxFuture<'_, Result<Vec<JournalReview>, SystemPortError>> {
        Box::pin(async move {
            ReadJournalReviews::new(self.repository.as_ref())
                .execute()
                .await
        })
    }

    fn review(
        &self,
        entry: JournalEntryId,
        text: JournalText,
    ) -> BoxFuture<'_, Result<JournalReview, JournalReviewError>> {
        Box::pin(async move {
            WriteJournalReview::new(self.repository.as_ref(), self.clock.as_ref())
                .execute(entry, text)
                .await
        })
    }

    fn remove(
        &self,
        entry: JournalEntryId,
    ) -> BoxFuture<'_, Result<JournalRemoval, SystemPortError>> {
        Box::pin(async move {
            RemoveJournalEntry::new(self.repository.as_ref())
                .execute(entry)
                .await
        })
    }
}

#[derive(Clone)]
pub struct JournalIpcState(Arc<dyn JournalSource>, Arc<BookCache>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DirectoryGeneration(u64);

#[derive(Debug, Default)]
struct BookCache(RwLock<Option<CachedBook>>);

type CachedBook = (DirectoryGeneration, Arc<JournalSymbolBook>);

impl BookCache {
    fn cached(&self, generation: DirectoryGeneration) -> Option<Arc<JournalSymbolBook>> {
        let guard = match self.0.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard
            .as_ref()
            .filter(|(cached, _book)| *cached == generation)
            .map(|(_cached, book)| Arc::clone(book))
    }

    fn book(&self, found: Option<&InstrumentDirectory>) -> Arc<JournalSymbolBook> {
        let Some(directory) = found else {
            return Arc::new(JournalSymbolBook::default());
        };
        let generation = DirectoryGeneration(directory.generation());
        if let Some(book) = self.cached(generation) {
            return book;
        }
        let book = Arc::new(build_book(directory));
        let stored = Some((generation, Arc::clone(&book)));
        match self.0.write() {
            Ok(mut guard) => *guard = stored,
            Err(poisoned) => *poisoned.into_inner() = stored,
        }
        book
    }
}

impl fmt::Debug for JournalIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JournalIpcState")
    }
}

impl JournalIpcState {
    #[must_use]
    pub fn from_repository<
        R: JournalRepository + JournalReviewRepository + JournalRemovalRepository + 'static,
        C: Clock + 'static,
    >(
        repository: Arc<R>,
        clock: Arc<C>,
    ) -> Self {
        Self(
            Arc::new(RepositoryJournal { repository, clock }),
            Arc::default(),
        )
    }

    #[must_use]
    pub fn from_source(source: Arc<dyn JournalSource>) -> Self {
        Self(source, Arc::default())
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct AddJournalReviewRequest {
    pub entry_id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct DeleteJournalEntryRequest {
    pub entry_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
pub enum JournalFolderScope {
    #[serde(rename = "copies")]
    Copies,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct JournalFolderRequest {
    pub scope: JournalFolderScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalFolder {
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiJournalFolderStatus {
    #[serde(rename = "opened")]
    Opened,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalFolderOpened {
    pub status: UiJournalFolderStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum UiJournalMarket {
    #[serde(rename = "KR")]
    Kr,
    #[serde(rename = "US")]
    Us,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalSymbol {
    pub symbol: String,
    pub market: UiJournalMarket,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalReview {
    pub id: String,
    pub text: String,
    pub written_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalEntry {
    pub id: String,
    pub text: String,
    pub written_at: String,
    pub symbols: Vec<UiJournalSymbol>,
    pub reviews: Vec<UiJournalReview>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalReviewWritten {
    pub entry_id: String,
    pub review: UiJournalReview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiJournalRemoval {
    #[serde(rename = "removed")]
    Removed,
    #[serde(rename = "already-gone")]
    AlreadyGone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiJournalRemoved {
    pub entry_id: String,
    pub outcome: UiJournalRemoval,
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
    pub id: String,
    pub date: String,
    pub written_at: String,
    pub text: String,
    pub symbols: Vec<UiJournalSymbol>,
    pub review_count: usize,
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

fn build_book(directory: &InstrumentDirectory) -> JournalSymbolBook {
    let listed = directory
        .entries()
        .into_iter()
        .filter(|entry| entry.master.row().listing_status == ListingStatus::Active)
        .map(|entry| JournalSymbol {
            market: entry.market,
            symbol: entry.master.row().symbol.clone(),
            name: entry.name,
        })
        .collect();
    JournalSymbolBook::new(listed)
}

fn symbol_book<R: Runtime>(app: &AppHandle<R>, state: &JournalIpcState) -> Arc<JournalSymbolBook> {
    let directory = app.try_state::<InstrumentDirectory>();
    state.1.book(directory.as_deref())
}

const fn to_market(market: KnownMarket) -> UiJournalMarket {
    match market {
        KnownMarket::Kr => UiJournalMarket::Kr,
        KnownMarket::Us => UiJournalMarket::Us,
    }
}

fn to_symbols(book: &JournalSymbolBook, text: &JournalText) -> Vec<UiJournalSymbol> {
    book.links(text)
        .into_iter()
        .map(|linked| UiJournalSymbol {
            symbol: linked.symbol.as_str().to_owned(),
            market: to_market(linked.market),
            name: linked.name.as_str().to_owned(),
        })
        .collect()
}

fn to_review(review: &JournalReview) -> Result<UiJournalReview, IpcError> {
    Ok(UiJournalReview {
        id: review.id.as_u64().to_string(),
        text: review.text.as_str().to_owned(),
        written_at: kst_iso(review.written_at).ok_or(error(IpcErrorKind::Bug))?,
    })
}

fn reviews_of(reviews: &[JournalReview], entry: JournalEntryId) -> Vec<&JournalReview> {
    reviews
        .iter()
        .filter(|review| review.entry == entry)
        .collect()
}

fn to_entry(
    entry: &JournalEntry,
    book: &JournalSymbolBook,
    reviews: &[JournalReview],
) -> Result<UiJournalEntry, IpcError> {
    Ok(UiJournalEntry {
        id: entry.id.as_u64().to_string(),
        text: entry.text.as_str().to_owned(),
        written_at: kst_iso(entry.written_at).ok_or(error(IpcErrorKind::Bug))?,
        symbols: to_symbols(book, &entry.text),
        reviews: reviews_of(reviews, entry.id)
            .into_iter()
            .map(to_review)
            .collect::<Result<_, _>>()?,
    })
}

pub(crate) fn to_journal(
    days: &[JournalDay],
    book: &JournalSymbolBook,
    reviews: &[JournalReview],
) -> Result<Vec<UiJournalDay>, IpcError> {
    days.iter()
        .map(|day| {
            Ok(UiJournalDay {
                date: date_iso(day.date),
                entries: day
                    .entries
                    .iter()
                    .map(|entry| to_entry(entry, book, reviews))
                    .collect::<Result<_, _>>()?,
            })
        })
        .collect()
}

fn entry_id(raw: &str) -> Result<JournalEntryId, IpcError> {
    raw.parse::<u64>()
        .ok()
        .filter(|value| raw == value.to_string())
        .map(JournalEntryId::new)
        .ok_or(error(IpcErrorKind::UserFixable))
}

fn last_written_at(days: &[JournalDay]) -> Result<Option<String>, IpcError> {
    days.iter()
        .flat_map(|day| &day.entries)
        .map(|entry| entry.written_at)
        .max()
        .map(|written_at| kst_iso(written_at).ok_or(error(IpcErrorKind::Bug)))
        .transpose()
}

fn to_notes(
    days: &[JournalDay],
    book: &JournalSymbolBook,
    reviews: &[JournalReview],
) -> Result<Vec<AiJournalNote>, IpcError> {
    days.iter()
        .flat_map(|day| day.entries.iter().map(move |entry| (day.date, entry)))
        .map(|(date, entry)| {
            Ok(AiJournalNote {
                id: entry.id.as_u64().to_string(),
                date: date_iso(date),
                written_at: kst_iso(entry.written_at).ok_or(error(IpcErrorKind::Bug))?,
                text: entry.text.as_str().to_owned(),
                symbols: to_symbols(book, &entry.text),
                review_count: reviews_of(reviews, entry.id).len(),
            })
        })
        .collect()
}

async fn read_all(
    state: &JournalIpcState,
) -> Result<(Vec<JournalDay>, Vec<JournalReview>), IpcError> {
    let days = state.0.days().await.map_err(|failure| storage(&failure))?;
    let reviews = state
        .0
        .reviews()
        .await
        .map_err(|failure| storage(&failure))?;
    Ok((days, reviews))
}

pub(crate) async fn mirror_days<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<(Vec<UiJournalDay>, JournalWindow), IpcError> {
    let state = managed(app)?;
    let (days, reviews) = read_all(&state).await?;
    let read = days.iter().map(|day| day.entries.len()).sum::<usize>();
    let window = if read >= usize::from(*JournalReadLimit::RECENT.as_u16()) {
        JournalWindow::Full
    } else {
        JournalWindow::Complete
    };
    Ok((
        to_journal(&days, &symbol_book(app, &state), &reviews)?,
        window,
    ))
}

fn mirror<R: Runtime>(app: &AppHandle<R>) -> Result<JournalMirror, IpcError> {
    app.try_state::<JournalMirror>()
        .map(|state| state.inner().clone())
        .ok_or(error(IpcErrorKind::NoData))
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
            let (days, reviews) = read_all(&state).await?;
            Ok(UiJournal {
                as_of: last_written_at(&days)?,
                days: to_journal(&days, &symbol_book(&app, &state), &reviews)?,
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
            let (days, reviews) = read_all(&state).await?;
            Ok(AiJournal {
                last_written_at: last_written_at(&days)?,
                notes: to_notes(&days, &symbol_book(&app, &state), &reviews)?,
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
    journal_mirror::refresh(&app);
    Ok(UiJournalWritten {
        date: date_iso(entry.date),
        entry: to_entry(&entry, &symbol_book(&app, &state), &[])?,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn add_journal_review<R: Runtime>(
    app: AppHandle<R>,
    request: AddJournalReviewRequest,
) -> Result<UiJournalReviewWritten, IpcError> {
    let entry = entry_id(&request.entry_id)?;
    let text =
        JournalText::try_new(&request.text).map_err(|_invalid| error(IpcErrorKind::UserFixable))?;
    let state = managed(&app)?;
    let review = state
        .0
        .review(entry, text)
        .await
        .map_err(|failure| match failure {
            JournalReviewError::NoEntry | JournalReviewError::Full => {
                error(IpcErrorKind::UserFixable)
            }
            JournalReviewError::Storage(system) => storage(&system),
        })?;
    journal_mirror::refresh(&app);
    Ok(UiJournalReviewWritten {
        entry_id: review.entry.as_u64().to_string(),
        review: to_review(&review)?,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn delete_journal_entry<R: Runtime>(
    app: AppHandle<R>,
    request: DeleteJournalEntryRequest,
) -> Result<UiJournalRemoved, IpcError> {
    let entry = entry_id(&request.entry_id)?;
    let state = managed(&app)?;
    let outcome = state
        .0
        .remove(entry)
        .await
        .map_err(|failure| storage(&failure))?;
    journal_mirror::refresh(&app);
    Ok(UiJournalRemoved {
        entry_id: entry.as_u64().to_string(),
        outcome: match outcome {
            JournalRemoval::Removed => UiJournalRemoval::Removed,
            JournalRemoval::AlreadyGone => UiJournalRemoval::AlreadyGone,
        },
    })
}

#[tauri::command]
#[specta::specta]
pub async fn get_journal_folder<R: Runtime>(
    app: AppHandle<R>,
    request: JournalFolderRequest,
) -> Result<UiJournalFolder, IpcError> {
    match request.scope {
        JournalFolderScope::Copies => Ok(UiJournalFolder {
            path: mirror(&app)?.folder().to_string_lossy().into_owned(),
        }),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn open_journal_folder<R: Runtime>(
    app: AppHandle<R>,
    request: JournalFolderRequest,
) -> Result<UiJournalFolderOpened, IpcError> {
    match request.scope {
        JournalFolderScope::Copies => {
            mirror(&app)?
                .open()
                .await
                .map_err(|failure| storage(&failure))?;
            journal_mirror::refresh(&app);
            Ok(UiJournalFolderOpened {
                status: UiJournalFolderStatus::Opened,
            })
        }
    }
}
