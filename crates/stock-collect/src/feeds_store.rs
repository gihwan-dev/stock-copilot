use std::collections::BTreeMap;
use std::fs;
use std::future::{Future, ready};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock, RwLockWriteGuard};

use application::{
    CollectedEntry, CollectedTimes, CredentialSource, DisclosureRepository, InformationError,
    NewsRepository, PublicationTime, ResetTime, ResponseMismatch, SourceState, SourceStatus,
    SourceStatusRepository, SystemFailure, SystemPort, SystemPortError, WriteCompleted,
};
use domain::{
    DataSource, Disclosure, DisclosureKey, InstrumentId, Nanosecond, NewsItem, OffsetSeconds,
    TimeError, Timestamp, UnixSeconds,
};
use serde::{Deserialize, Serialize};

use crate::feeds_records::source_name;
use crate::toss_store::{StoreFailure, write_atomic};

const STATUS_FILE: &str = "source_status.json";
const STATUS_VERSION: u32 = 1;

fn written<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    match lock.write() {
        Ok(guard) => guard,
        Err(poisoned) => PoisonError::into_inner(poisoned),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Arrival {
    pub(crate) entry: CollectedEntry,
    pub(crate) published: PublicationTime,
}

#[derive(Debug, Default)]
pub(crate) struct Arrivals(RwLock<Vec<Arrival>>);

impl Arrivals {
    pub(crate) fn into_arrivals(self) -> Vec<Arrival> {
        match self.0.into_inner() {
            Ok(found) => found,
            Err(poisoned) => PoisonError::into_inner(poisoned),
        }
    }

    fn arrive(&self, entry: CollectedEntry) -> WriteCompleted {
        written(&self.0).push(Arrival {
            entry,
            published: PublicationTime::NotProvided,
        });
        WriteCompleted
    }

    fn stamp(&self, entry: &CollectedEntry, published: PublicationTime) -> WriteCompleted {
        if let Some(found) = written(&self.0)
            .iter_mut()
            .rev()
            .find(|arrival| arrival.entry == *entry)
        {
            found.published = published;
        }
        WriteCompleted
    }

    fn find(&self, key: &DisclosureKey) -> Option<Disclosure> {
        written(&self.0)
            .iter()
            .find_map(|arrival| match &arrival.entry {
                CollectedEntry::Disclosure(item) if item.key() == key => Some(item.clone()),
                CollectedEntry::Disclosure(_) | CollectedEntry::News(_) => None,
            })
    }
}

impl NewsRepository for Arrivals {
    fn store(
        &self,
        item: &NewsItem,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(self.arrive(CollectedEntry::News(item.clone()))))
    }

    fn for_instrument(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Vec<NewsItem>, SystemPortError>> + Send {
        ready(Ok(Vec::new()))
    }
}

impl DisclosureRepository for Arrivals {
    fn store_disclosure(
        &self,
        item: &Disclosure,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(self.arrive(CollectedEntry::Disclosure(item.clone()))))
    }

    fn disclosure(
        &self,
        key: &DisclosureKey,
    ) -> impl Future<Output = Result<Option<Disclosure>, SystemPortError>> + Send {
        ready(Ok(self.find(key)))
    }

    fn disclosures_for_instrument(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Vec<Disclosure>, SystemPortError>> + Send {
        ready(Ok(Vec::new()))
    }
}

impl CollectedTimes for Arrivals {
    fn record_times(
        &self,
        entry: &CollectedEntry,
        published_at: PublicationTime,
        _collected_at: Timestamp,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(self.stamp(entry, published_at)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusLine {
    source: String,
    state: String,
    last_success_at: Option<i64>,
    last_attempt_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusDocument {
    version: u32,
    sources: Vec<StatusLine>,
}

const STATES: [SourceState; 9] = [
    SourceState::NeverRun,
    SourceState::Healthy,
    SourceState::NoData,
    SourceState::NotConfigured,
    SourceState::Failed(InformationError::Unavailable(ResetTime::NotProvided)),
    SourceState::Failed(InformationError::InvalidResponse(ResponseMismatch::Schema)),
    SourceState::Failed(InformationError::InvalidResponse(
        ResponseMismatch::Validation,
    )),
    SourceState::Failed(InformationError::InvalidCredential(CredentialSource::Dart)),
    SourceState::Failed(InformationError::InvalidCredential(CredentialSource::Fred)),
];

const fn state_word(state: SourceState) -> &'static str {
    match state {
        SourceState::NeverRun => "never_run",
        SourceState::Healthy => "healthy",
        SourceState::NoData => "no_data",
        SourceState::NotConfigured => "not_configured",
        SourceState::Failed(InformationError::Unavailable(_)) => "unavailable",
        SourceState::Failed(InformationError::InvalidResponse(ResponseMismatch::Schema)) => {
            "invalid_schema"
        }
        SourceState::Failed(InformationError::InvalidResponse(ResponseMismatch::Validation)) => {
            "invalid_validation"
        }
        SourceState::Failed(InformationError::InvalidCredential(CredentialSource::Dart)) => {
            "credential_dart"
        }
        SourceState::Failed(InformationError::InvalidCredential(CredentialSource::Fred)) => {
            "credential_fred"
        }
    }
}

fn state_of(word: &str) -> Option<SourceState> {
    STATES.into_iter().find(|state| state_word(*state) == word)
}

fn source_word(source: DataSource) -> &'static str {
    source_name(source)
}

fn source_of(word: &str) -> Option<DataSource> {
    DataSource::all()
        .into_iter()
        .find(|source| source_word(*source) == word)
}

fn moment(seconds: Option<i64>) -> Result<Option<Timestamp>, TimeError> {
    seconds
        .map(|value| {
            Timestamp::from_parts(
                UnixSeconds::new(value),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
        })
        .transpose()
}

fn status_of(line: &StatusLine) -> Option<SourceStatus> {
    let success = moment(line.last_success_at).ok()?;
    let attempt = moment(line.last_attempt_at).ok()?;
    SourceStatus::try_new(
        source_of(&line.source)?,
        state_of(&line.state)?,
        success,
        attempt,
    )
    .ok()
}

fn line_of(status: &SourceStatus) -> StatusLine {
    let seconds = |at: Option<Timestamp>| at.map(|found| *found.utc_seconds().as_i64());
    StatusLine {
        source: source_word(status.source()).to_owned(),
        state: state_word(status.state()).to_owned(),
        last_success_at: seconds(status.last_success_at()),
        last_attempt_at: seconds(status.last_attempt_at()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Repairs(pub(crate) usize);

fn read_statuses(
    path: &Path,
) -> Result<(BTreeMap<DataSource, SourceStatus>, Repairs), StoreFailure> {
    let text = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((BTreeMap::new(), Repairs::default()));
        }
        Err(error) => return Err(error.into()),
    };
    let Some(document) = serde_json::from_slice::<StatusDocument>(&text)
        .ok()
        .filter(|document| document.version == STATUS_VERSION)
    else {
        return Ok((BTreeMap::new(), Repairs(1)));
    };
    let mut statuses = BTreeMap::new();
    let mut repairs = Repairs::default();
    for line in &document.sources {
        match status_of(line) {
            Some(status) if !statuses.contains_key(&status.source()) => {
                let _fresh = statuses.insert(status.source(), status);
            }
            Some(_) | None => repairs.0 = repairs.0.saturating_add(1),
        }
    }
    Ok((statuses, repairs))
}

#[derive(Debug)]
pub(crate) struct FileStatuses {
    path: PathBuf,
    statuses: RwLock<BTreeMap<DataSource, SourceStatus>>,
    repairs: Repairs,
}

impl FileStatuses {
    pub(crate) fn open(dir: &Path) -> Result<Self, StoreFailure> {
        let path = dir.join(STATUS_FILE);
        let (statuses, repairs) = read_statuses(&path)?;
        Ok(Self {
            path,
            statuses: RwLock::new(statuses),
            repairs,
        })
    }

    pub(crate) const fn repairs(&self) -> Repairs {
        self.repairs
    }

    pub(crate) fn commit(&self) -> Result<(), StoreFailure> {
        let sources = written(&self.statuses)
            .values()
            .map(line_of)
            .collect::<Vec<StatusLine>>();
        let document = StatusDocument {
            version: STATUS_VERSION,
            sources,
        };
        let text = serde_json::to_string(&document).map_err(|_error| StoreFailure)?;
        write_atomic(&self.path, text.as_bytes())
    }

    fn current(&self, source: DataSource) -> Option<SourceStatus> {
        written(&self.statuses).get(&source).copied()
    }

    fn put(&self, status: SourceStatus) -> WriteCompleted {
        let _previous = written(&self.statuses).insert(status.source(), status);
        WriteCompleted
    }
}

impl SourceStatusRepository for FileStatuses {
    fn find(
        &self,
        source: DataSource,
    ) -> impl Future<Output = Result<Option<SourceStatus>, SystemPortError>> + Send {
        ready(Ok(self.current(source)))
    }

    fn list_all(&self) -> impl Future<Output = Result<Vec<SourceStatus>, SystemPortError>> + Send {
        ready(Ok(written(&self.statuses).values().copied().collect()))
    }

    fn save(
        &self,
        status: &SourceStatus,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(self.put(*status)))
    }
}

fn moved(status: SourceStatus, source: DataSource) -> Result<SourceStatus, SystemPortError> {
    SourceStatus::try_new(
        source,
        status.state(),
        status.last_success_at(),
        status.last_attempt_at(),
    )
    .map_err(|_error| SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData))
}

#[derive(Debug)]
pub(crate) struct Relabelled<'a> {
    pub(crate) inner: &'a FileStatuses,
    pub(crate) shown: DataSource,
}

impl SourceStatusRepository for Relabelled<'_> {
    fn find(
        &self,
        source: DataSource,
    ) -> impl Future<Output = Result<Option<SourceStatus>, SystemPortError>> + Send {
        ready(
            self.inner
                .current(self.shown)
                .map(|status| moved(status, source))
                .transpose(),
        )
    }

    fn list_all(&self) -> impl Future<Output = Result<Vec<SourceStatus>, SystemPortError>> + Send {
        ready(Ok(written(&self.inner.statuses)
            .values()
            .copied()
            .collect()))
    }

    fn save(
        &self,
        status: &SourceStatus,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(moved(*status, self.shown).map(|shown| self.inner.put(shown)))
    }
}
