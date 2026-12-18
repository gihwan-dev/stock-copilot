use std::collections::BTreeSet;
use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use application::{
    Clock, CollectFeed, DataAvailability, EventBus, FeedCursor, FeedRound, FeedRoundOutcome,
    FeedSource, InformationError, MacroObservation, MacroSeries, MacroSeriesId, NewsFeed,
    RecordSourceStatus, SecretKey, SecretStore, SecretValue, SourceAttemptOutcome, SystemPortError,
    feed_data_source,
};
use domain::{
    CalendarDate, CalendarYear, DataSource, Nanosecond, SpanSeconds, TimeSpan, Timestamp,
};
use serde_json::Value;
use sources::{
    DartDisclosureClient, FredSeries, HttpDataSource, PressMacroSource, RssNewsFeed,
    SourceEndpoint, SourceHttpClient, SourcePayload, SourceWait, TreasuryTenor, UsMacroClient,
    build_treasury_yield_url, kst_date, parse_treasury_yield_xml,
};

use crate::account_guard::AccountNumbers;
use crate::cli::FeedsOptions;
use crate::env::{CollectEnvVar, EnvSource};
use crate::exit::CollectExit;
use crate::feeds_anchor::{Span, span};
use crate::feeds_budget::Allowance;
use crate::feeds_progress::Progress;
pub use crate::feeds_records::source_name;
use crate::feeds_records::{
    Cap, FeedFailure, FeedNote, Health, Idle, Line, Remark, Row, macro_record,
};
use crate::feeds_sources::{
    DartApiFeed, DartRssFeed, KindFeed, Ledger, Sidecar, Watched, cut_off, fetched,
};
use crate::feeds_store::{Arrival, Arrivals, Discard, FileStatuses};
use crate::notion::{CollectPlatform, WallClock};
use crate::secret_store::EnvSecretStore;
use crate::sync_report::SourceEntry;
use crate::toss::{Placement, placement};
use crate::toss_records::{OutFile, Overlap};
use crate::toss_store::{Completeness, Counts, Store, damaged_state, prepare_dir};
use crate::toss_support::LiveClock;
use crate::write_line;

const MACRO_DAYS: u64 = 30;
const PLANNED_DART_PAGES_PER_DAY: usize = 30;
const LOCK_FILE: &str = ".feeds.lock";
const LOCK_MODE: u32 = 0o600;
const PRESS: [PressMacroSource; 5] = [
    PressMacroSource::Hankyung,
    PressMacroSource::Maekyung,
    PressMacroSource::Yonhap,
    PressMacroSource::BankOfKorea,
    PressMacroSource::FederalReserve,
];
const CLOCK_UNREAD: &str = "시스템 시계를 읽지 못했습니다.";
const UNPREPARED: &str = "공시·뉴스·거시 수집을 실행할 환경을 준비하지 못했습니다.";
const NOT_REQUESTED: &str = "공시·뉴스·거시 소스에 요청하지 않았습니다.";

pub struct FeedsRuntime {
    pub home: Option<PathBuf>,
    pub clock: Arc<dyn WallClock>,
    pub wait: Arc<dyn SourceWait>,
    pub endpoint: SourceEndpoint,
}

impl fmt::Debug for FeedsRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FeedsRuntime")
    }
}

#[must_use]
pub fn default_out_dir(home: &Path) -> PathBuf {
    home.join(".local")
        .join("state")
        .join("stock-collect")
        .join("feeds")
}

struct Keys {
    dart: Option<Arc<SecretValue>>,
    fred: Option<Arc<SecretValue>>,
}

struct Started(Timestamp);

impl Clock for Started {
    fn now(&self) -> Timestamp {
        self.0
    }
}

struct Kit<'a> {
    started: Started,
    progress: Progress,
    client: Arc<SourceHttpClient>,
    allowance: Arc<Allowance>,
    clock: &'a LiveClock,
    events: EventBus,
    statuses: &'a FileStatuses,
    keys: Keys,
    today: CalendarDate,
    since: CalendarDate,
    span: Span,
}

impl Kit<'_> {
    async fn record(&self, source: DataSource, attempt: SourceAttemptOutcome, row: &mut Row) {
        match RecordSourceStatus::new(self.statuses, &self.started, &self.events)
            .record(source, attempt)
            .await
        {
            Ok(_report) => {}
            Err(_error) => row.fail(FeedFailure::Storage),
        }
    }

    async fn settle(&self, row: &mut Row) {
        if row.failures.contains(&FeedFailure::Storage) {
            return;
        }
        let attempt = match (row.idle, row.health()) {
            (Some(Idle::ReplacedByApi), _) => return,
            (Some(Idle::MissingKey(_)), _) => SourceAttemptOutcome::NotConfigured,
            (None, Health::Broken) => SourceAttemptOutcome::Failed(row.error.unwrap_or(cut_off())),
            (None, Health::Kept) if row.records.is_empty() => SourceAttemptOutcome::NoData,
            (None, Health::Kept) => SourceAttemptOutcome::Succeeded,
        };
        self.record(row.source, attempt, row).await;
    }
}

async fn run<F: NewsFeed>(
    kit: &Kit<'_>,
    feed: &F,
    sidecar: &Sidecar,
) -> (Result<FeedRound, SystemPortError>, Vec<Arrival>) {
    let arrivals = Arrivals::default();
    let round = CollectFeed::new(&arrivals, &Discard, kit.clock, &kit.events)
        .with_times(&arrivals)
        .collect(
            &Watched::new(feed, sidecar, &kit.allowance),
            FeedCursor::Start,
        )
        .await;
    (round, arrivals.into_arrivals())
}

fn finish(
    mut row: Row,
    round: Result<FeedRound, SystemPortError>,
    arrivals: Vec<Arrival>,
    ledger: Ledger,
) -> Row {
    for failure in ledger.failures {
        row.fail(failure);
    }
    if let Some(error) = ledger.error {
        row.fault(error);
    }
    for (note, count) in ledger.notes {
        row.note(note, count);
    }
    row.pages = ledger.pages;
    row.cap = ledger.cap;
    match round.map(|found| found.outcome) {
        Ok(
            FeedRoundOutcome::Collected | FeedRoundOutcome::NoData | FeedRoundOutcome::SourceFailed,
        ) => {}
        Ok(FeedRoundOutcome::NotConfigured) | Err(_) => row.fail(FeedFailure::Internal),
    }
    row.take_arrivals(arrivals, &ledger.facts);
    row
}

async fn kind_row(kit: &Kit<'_>) -> Row {
    kit.allowance.start(1);
    let sidecar = Sidecar::default();
    let feed = KindFeed {
        client: &kit.client,
        sidecar: &sidecar,
    };
    let (round, arrivals) = run(kit, &feed, &sidecar).await;
    let fresh = Row::new(DataSource::KindDisclosure, OutFile::Disclosure);
    let mut row = finish(fresh, round, arrivals, sidecar.into_ledger());
    row.gap(kit.span.kind);
    row
}

const fn dart_requests(days: usize) -> usize {
    days.saturating_mul(PLANNED_DART_PAGES_PER_DAY)
}

async fn dart_api_row(kit: &Kit<'_>, key: Arc<SecretValue>) -> Row {
    kit.allowance.start(dart_requests(kit.span.dart_days.len()));
    let sidecar = Sidecar::default();
    let feed = DartApiFeed {
        dart: DartDisclosureClient::new(Arc::clone(&kit.client), Some(key)),
        client: &kit.client,
        days: kit.span.dart_days.clone(),
        progress: &kit.progress,
        sidecar: &sidecar,
        allowance: &kit.allowance,
    };
    let (round, arrivals) = run(kit, &feed, &sidecar).await;
    let fresh = Row::new(DataSource::DartDisclosureApi, OutFile::Disclosure);
    let mut row = finish(fresh, round, arrivals, sidecar.into_ledger());
    row.gap(kit.span.dart_api);
    row
}

async fn dart_rss_row(kit: &Kit<'_>, reason: Option<Remark>) -> Row {
    kit.allowance.start(1);
    let sidecar = Sidecar::default();
    let feed = DartRssFeed {
        client: &kit.client,
        sidecar: &sidecar,
    };
    let (round, arrivals) = run(kit, &feed, &sidecar).await;
    let fresh = Row::new(DataSource::DartDisclosureRss, OutFile::Disclosure);
    let mut row = finish(fresh, round, arrivals, sidecar.into_ledger());
    if let Some(remark) = reason {
        row.remark(remark);
    }
    row.gap(kit.span.dart_rss);
    row
}

async fn dart_rows(kit: &Kit<'_>) -> [Row; 2] {
    let Some(key) = kit.keys.dart.clone() else {
        let api = Row::idle(
            DataSource::DartDisclosureApi,
            OutFile::Disclosure,
            Idle::MissingKey(CollectEnvVar::DartApiKey),
        );
        return [api, dart_rss_row(kit, None).await];
    };
    let api = dart_api_row(kit, key).await;
    let rss = match api.health() {
        Health::Kept => Row::idle(
            DataSource::DartDisclosureRss,
            OutFile::Disclosure,
            Idle::ReplacedByApi,
        ),
        Health::Broken => dart_rss_row(kit, Some(Remark::FallbackForApi)).await,
    };
    [api, rss]
}

async fn press_row(kit: &Kit<'_>, press: PressMacroSource) -> Row {
    kit.allowance.start(press.default_feed_urls().len());
    let sidecar = Sidecar::default();
    let feed = RssNewsFeed::new(Arc::clone(&kit.client), press);
    let source = feed_data_source(&FeedSource::News(press.news_source()));
    let (round, arrivals) = run(kit, &feed, &sidecar).await;
    finish(
        Row::new(source, OutFile::News),
        round,
        arrivals,
        sidecar.into_ledger(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Continue,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trouble {
    Clean,
    Hit,
}

type Answer = Result<DataAvailability<Vec<MacroObservation>>, InformationError>;

struct Tally {
    row: Row,
    answered: usize,
    trouble: Trouble,
}

impl Tally {
    const fn new(source: DataSource) -> Self {
        Self {
            row: Row::new(source, OutFile::MacroObservation),
            answered: 0,
            trouble: Trouble::Clean,
        }
    }

    fn absorb(&mut self, answer: Answer) -> Flow {
        match answer {
            Ok(DataAvailability::Available(list)) => {
                self.answered = self.answered.saturating_add(1);
                for observation in &list {
                    self.row
                        .offer(Ok(macro_record(self.row.source, observation)));
                }
                Flow::Continue
            }
            Ok(DataAvailability::NoData) => {
                self.answered = self.answered.saturating_add(1);
                Flow::Continue
            }
            Ok(DataAvailability::NotConfigured) => self.stop(FeedFailure::Internal),
            Err(error) => {
                self.row.fault(error);
                self.trouble = Trouble::Hit;
                match error {
                    InformationError::InvalidCredential(_) => Flow::Stop,
                    InformationError::Unavailable(_) | InformationError::InvalidResponse(_) => {
                        Flow::Continue
                    }
                }
            }
        }
    }

    fn stop(&mut self, failure: FeedFailure) -> Flow {
        self.row.fail(failure);
        self.trouble = Trouble::Hit;
        Flow::Stop
    }

    fn close(mut self) -> Row {
        match self.trouble {
            Trouble::Hit if self.answered > 0 => self.row.fail(FeedFailure::Partial),
            Trouble::Hit | Trouble::Clean => {}
        }
        self.row
    }
}

async fn fred_row(kit: &Kit<'_>) -> Row {
    let Some(key) = kit.keys.fred.clone() else {
        let row = Row::idle(
            DataSource::Fred,
            OutFile::MacroObservation,
            Idle::MissingKey(CollectEnvVar::FredApiKey),
        );
        return row;
    };
    kit.allowance.start(FredSeries::ALL.len());
    let series_client = UsMacroClient::new(Arc::clone(&kit.client), Some(key));
    let mut tally = Tally::new(DataSource::Fred);
    for series in FredSeries::ALL {
        let flow = match MacroSeriesId::try_new(series.series_id()) {
            Ok(id) => match kit
                .allowance
                .within(series_client.daily_values(&id, kit.since, kit.today))
                .await
            {
                Some(answer) => tally.absorb(answer),
                None => tally.stop(FeedFailure::RateLimited),
            },
            Err(_error) => tally.stop(FeedFailure::Internal),
        };
        match flow {
            Flow::Continue => {}
            Flow::Stop => break,
        }
    }
    tally.close()
}

fn treasury_answers(
    kit: &Kit<'_>,
    fetch: Result<Option<SourcePayload>, InformationError>,
) -> Vec<Answer> {
    match fetch {
        Ok(Some(payload)) => TreasuryTenor::ALL
            .into_iter()
            .map(|tenor| {
                parse_treasury_yield_xml(payload.body(), tenor, kit.since, kit.today)
                    .map(DataAvailability::Available)
            })
            .collect(),
        Ok(None) => vec![Ok(DataAvailability::NoData)],
        Err(error) => vec![Err(error)],
    }
}

async fn treasury_row(kit: &Kit<'_>) -> Row {
    let years: Vec<i32> = (*kit.since.year().as_i32()..=*kit.today.year().as_i32()).collect();
    kit.allowance.start(years.len());
    let mut tally = Tally::new(DataSource::UsTreasury);
    'years: for year in years {
        let url = build_treasury_yield_url(CalendarYear::new(year));
        let Some(fetch) = kit
            .allowance
            .within(fetched(&kit.client, HttpDataSource::UsTreasury, &url))
            .await
        else {
            match tally.stop(FeedFailure::RateLimited) {
                Flow::Continue => continue,
                Flow::Stop => break,
            }
        };
        for answer in treasury_answers(kit, fetch) {
            match tally.absorb(answer) {
                Flow::Continue => {}
                Flow::Stop => break 'years,
            }
        }
    }
    tally.close()
}

async fn gather(kit: &Kit<'_>) -> Vec<Row> {
    let mut rows = vec![kind_row(kit).await];
    rows.extend(dart_rows(kit).await);
    for press in PRESS {
        rows.push(press_row(kit, press).await);
    }
    rows.push(fred_row(kit).await);
    rows.push(treasury_row(kit).await);
    rows
}

fn judge_caps(store: &mut Store, rows: &mut [Row]) {
    for row in rows.iter_mut() {
        let later: Vec<Value> = match &row.cap {
            Cap::Clear => continue,
            Cap::Reached(receipts) => row
                .records
                .iter()
                .filter(|record| {
                    record
                        .get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| receipts.contains(id))
                })
                .cloned()
                .collect(),
        };
        let before = store.repaired(row.file);
        match store.overlap(row.file, &later) {
            Ok(Overlap::Overlaps) => {}
            Ok(Overlap::Apart) | Err(_) => row.fail(FeedFailure::CapReached),
        }
        row.note(
            FeedNote::Repaired,
            store.repaired(row.file).saturating_sub(before),
        );
    }
}

fn store_rows(dir: &Path, rows: &mut [Row]) -> Vec<Option<Counts>> {
    let mut store = Store::open(dir);
    judge_caps(&mut store, rows);
    let mut counts = Vec::new();
    for row in rows.iter_mut() {
        if row.idle.is_some() {
            counts.push(Some(Counts::default()));
            continue;
        }
        let before = store.repaired(row.file);
        match store.save(
            row.file,
            &row.records,
            Completeness::Partial,
            &BTreeSet::new(),
        ) {
            Ok(found) => counts.push(Some(found)),
            Err(_error) => {
                row.fail(FeedFailure::Storage);
                counts.push(None);
            }
        }
        row.note(
            FeedNote::Repaired,
            store.repaired(row.file).saturating_sub(before),
        );
    }
    if store.commit().is_err() {
        storage_failed(rows);
    }
    counts
}

fn store_and_keep(
    dir: &Path,
    kit: &Kit<'_>,
    rows: &mut [Row],
    guard: Option<&AccountNumbers>,
) -> Vec<Option<Counts>> {
    if let Some(numbers) = guard {
        for row in rows.iter_mut() {
            row.screen(numbers);
        }
    }
    let counts = store_rows(dir, rows);
    for row in rows.iter_mut() {
        if row.pages.is_empty() || row.failures.contains(&FeedFailure::Storage) {
            continue;
        }
        if kit
            .progress
            .merged(&row.pages, kit.span.oldest)
            .save(dir)
            .is_err()
        {
            row.fail(FeedFailure::Storage);
        }
    }
    counts
}

fn storage_failed(rows: &mut [Row]) {
    for row in rows.iter_mut().filter(|row| row.idle.is_none()) {
        row.fail(FeedFailure::Storage);
    }
}

fn verdict(rows: &[Row]) -> CollectExit {
    let attempted = rows.iter().filter(|row| row.idle.is_none()).count();
    let failed = rows.iter().filter(|row| !row.failures.is_empty()).count();
    if failed == 0 {
        CollectExit::Success
    } else if failed >= attempted {
        CollectExit::FeedsFailed
    } else {
        CollectExit::LoadPartiallyFailed
    }
}

fn fail<Err: Write>(err: &mut Err, message: &str, exit: CollectExit) -> CollectExit {
    write_line(err, &format!("{message} {NOT_REQUESTED}"));
    exit
}

struct Prepared {
    runtime: FeedsRuntime,
    out_dir: PathBuf,
    started: Timestamp,
}

fn prepare<P: CollectPlatform, Err: Write>(
    options: &FeedsOptions,
    platform: &P,
    err: &mut Err,
) -> Result<Prepared, CollectExit> {
    let Some(runtime) = platform.feeds_runtime() else {
        return Err(fail(
            err,
            "공시·뉴스·거시 수집을 실행할 환경을 준비하지 못했습니다.",
            CollectExit::RuntimeUnavailable,
        ));
    };
    let Some(out_dir) = options
        .out_dir
        .clone()
        .or_else(|| runtime.home.as_deref().map(default_out_dir))
    else {
        return Err(fail(
            err,
            "홈 폴더를 알 수 없어 출력 폴더를 정하지 못했습니다. --out-dir <폴더>를 주세요.",
            CollectExit::ConfigInvalid,
        ));
    };
    let Ok(started) = runtime.clock.read() else {
        return Err(fail(
            err,
            "시스템 시계를 읽지 못했습니다.",
            CollectExit::ClockUnavailable,
        ));
    };
    match placement(&out_dir) {
        Placement::Outside => {}
        Placement::InsideRepository => {
            return Err(fail(
                err,
                "출력 폴더가 git 작업 사본(또는 Cargo 작업 공간) 안에 있어 수집 결과를 쓰지 않습니다. 저장소 밖 폴더를 --out-dir로 주세요.",
                CollectExit::ConfigInvalid,
            ));
        }
        Placement::ParentSteps => {
            return Err(fail(
                err,
                "출력 폴더 경로에 `..`가 있어 실제 위치를 확정할 수 없습니다. `..` 없는 절대 경로를 --out-dir로 주세요.",
                CollectExit::ConfigInvalid,
            ));
        }
    }
    if prepare_dir(&out_dir).is_err() {
        return Err(fail(
            err,
            "출력 폴더를 만들거나 쓸 수 없습니다.",
            CollectExit::OutputFailed,
        ));
    }
    Ok(Prepared {
        runtime,
        out_dir,
        started,
    })
}

fn hold<Err: Write>(dir: &Path, err: &mut Err) -> Result<File, CollectExit> {
    let opened = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(LOCK_MODE)
        .open(dir.join(LOCK_FILE));
    let refusal = match opened.map(|file| (file.try_lock(), file)) {
        Ok((Ok(()), file)) => return Ok(file),
        Ok((Err(TryLockError::WouldBlock), _)) => {
            "다른 feeds 수집이 같은 출력 폴더를 쓰고 있습니다. 그 수집이 끝난 뒤 다시 실행하세요."
        }
        Ok((Err(TryLockError::Error(_)), _)) | Err(_) => {
            "출력 폴더의 잠금 파일을 열거나 잠그지 못했습니다."
        }
    };
    Err(fail(err, refusal, CollectExit::OutputFailed))
}

async fn loaded(store: &EnvSecretStore) -> Result<Keys, SystemPortError> {
    Ok(Keys {
        dart: store.load(SecretKey::DartApiKey).await?.map(Arc::new),
        fred: store.load(SecretKey::FredApiKey).await?.map(Arc::new),
    })
}

fn window(started: Timestamp) -> Option<(CalendarDate, CalendarDate)> {
    let span = TimeSpan::try_new(
        SpanSeconds::new(MACRO_DAYS.checked_mul(86_400)?),
        Nanosecond::new(0),
    )
    .ok()?;
    let today = kst_date(started)?;
    let since = kst_date(started.checked_sub(span).ok()?)?;
    Some((since, today))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Delivery {
    Written,
    Failed,
}

fn report<Out: Write>(
    out: &mut Out,
    rows: &[Row],
    counts: &[Option<Counts>],
    repairs: usize,
) -> (Delivery, Vec<SourceEntry>) {
    let entries: Vec<SourceEntry> = rows
        .iter()
        .zip(counts)
        .map(|(row, found)| {
            Line {
                row,
                counts: *found,
            }
            .entry()
        })
        .collect();
    let status = (repairs > 0).then(|| format!("수집 상태: 손상 복구 {repairs}"));
    let delivery = if entries
        .iter()
        .map(|entry| entry.line.clone())
        .chain(status)
        .all(|text| writeln!(out, "{text}").is_ok())
    {
        Delivery::Written
    } else {
        Delivery::Failed
    };
    (delivery, entries)
}

struct Opened {
    statuses: FileStatuses,
    damaged: usize,
    client: Arc<SourceHttpClient>,
    allowance: Arc<Allowance>,
    keys: Keys,
}

fn open<E: EnvSource>(
    env: &E,
    prepared: &Prepared,
    clock: &LiveClock,
    runtime: &tokio::runtime::Runtime,
) -> Result<Opened, (&'static str, CollectExit)> {
    let unavailable = (
        "공시·뉴스·거시 수집을 실행할 환경을 준비하지 못했습니다.",
        CollectExit::RuntimeUnavailable,
    );
    let unreadable = (
        "출력 폴더의 수집 상태 파일을 읽지 못했습니다.",
        CollectExit::OutputFailed,
    );
    let keys = runtime
        .block_on(loaded(&EnvSecretStore::feeds_from_env(env)))
        .map_err(|_error| unavailable)?;
    let allowance = Arc::new(Allowance::new(Arc::clone(&prepared.runtime.wait)));
    let shared = Arc::clone(&allowance);
    let budgeted: Arc<dyn SourceWait> = shared;
    let client = SourceHttpClient::new(
        prepared.runtime.endpoint,
        Arc::new(clock.clone()),
        budgeted,
        None,
    )
    .map_err(|_error| unavailable)?;
    let statuses = FileStatuses::open(&prepared.out_dir).map_err(|_error| unreadable)?;
    let damaged = damaged_state(&prepared.out_dir).map_err(|_error| unreadable)?;
    Ok(Opened {
        statuses,
        damaged,
        client: Arc::new(client),
        allowance,
        keys,
    })
}

pub(crate) fn feeds_collect<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &FeedsOptions,
    (env, platform): (&E, &P),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    feeds_stage(options, (env, platform), (out, err), None).exit
}

#[derive(Debug)]
pub(crate) struct FeedsRun {
    pub(crate) exit: CollectExit,
    pub(crate) folder: Option<PathBuf>,
    pub(crate) entries: Vec<SourceEntry>,
    pub(crate) repairs: usize,
}

impl From<CollectExit> for FeedsRun {
    fn from(exit: CollectExit) -> Self {
        Self {
            exit,
            folder: None,
            entries: Vec::new(),
            repairs: 0,
        }
    }
}

pub(crate) fn feeds_stage<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &FeedsOptions,
    (env, platform): (&E, &P),
    (out, err): (&mut Out, &mut Err),
    guard: Option<&AccountNumbers>,
) -> FeedsRun {
    let prepared = match prepare(options, platform, err) {
        Ok(prepared) => prepared,
        Err(exit) => return exit.into(),
    };
    let _lock = match hold(&prepared.out_dir, err) {
        Ok(file) => file,
        Err(exit) => return exit.into(),
    };
    let Some((since, today)) = window(prepared.started) else {
        return fail(err, CLOCK_UNREAD, CollectExit::ClockUnavailable).into();
    };
    let clock = LiveClock::new(Arc::clone(&prepared.runtime.clock), prepared.started);
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return fail(err, UNPREPARED, CollectExit::RuntimeUnavailable).into();
    };
    let opened = match open(env, &prepared, &clock, &runtime) {
        Ok(opened) => opened,
        Err((message, exit)) => return fail(err, message, exit).into(),
    };
    let Some(span) = span(&prepared.out_dir, &opened.statuses, prepared.started, today) else {
        return fail(err, CLOCK_UNREAD, CollectExit::ClockUnavailable).into();
    };
    let kit = Kit {
        started: Started(prepared.started),
        progress: Progress::load(&prepared.out_dir),
        client: opened.client,
        allowance: opened.allowance,
        clock: &clock,
        events: EventBus::default(),
        statuses: &opened.statuses,
        keys: opened.keys,
        today,
        since,
        span,
    };
    let mut rows = runtime.block_on(gather(&kit));
    let counts = store_and_keep(&prepared.out_dir, &kit, &mut rows, guard);
    runtime.block_on(settle_all(&kit, &mut rows));
    let (exit, entries, repairs) = conclude(
        (out, err),
        (&opened.statuses, opened.damaged),
        rows,
        &counts,
    );
    FeedsRun {
        exit,
        folder: Some(prepared.out_dir),
        entries,
        repairs,
    }
}

async fn settle_all(kit: &Kit<'_>, rows: &mut [Row]) {
    for row in rows.iter_mut() {
        kit.settle(row).await;
    }
}

fn conclude<Out: Write, Err: Write>(
    (out, err): (&mut Out, &mut Err),
    (statuses, damaged): (&FileStatuses, usize),
    mut rows: Vec<Row>,
    counts: &[Option<Counts>],
) -> (CollectExit, Vec<SourceEntry>, usize) {
    if statuses.commit().is_err() {
        storage_failed(&mut rows);
    }
    let repairs = statuses.repairs().0.saturating_add(damaged);
    let (delivery, entries) = report(out, &rows, counts, repairs);
    let exit = match delivery {
        Delivery::Written => verdict(&rows),
        Delivery::Failed => {
            write_line(err, "표준 출력에 결과를 기록하지 못했습니다.");
            CollectExit::OutputFailed
        }
    };
    (exit, entries, repairs)
}
