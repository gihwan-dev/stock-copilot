use std::collections::BTreeSet;
use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use application::{
    CollectFeed, DataAvailability, EventBus, FeedCursor, FeedRound, FeedRoundOutcome, FeedSource,
    InformationError, MacroObservation, MacroSeries, MacroSeriesId, NewsFeed, RecordSourceStatus,
    ResponseMismatch, SecretKey, SecretStore, SecretValue, SourceAttemptOutcome,
    SourceStatusRepository, SystemPortError, feed_data_source,
};
use domain::{
    CalendarDate, CalendarYear, DataSource, Nanosecond, SpanSeconds, TimeSpan, Timestamp,
};
use sources::{
    DartDisclosureClient, FredSeries, HttpDataSource, PressMacroSource, RssNewsFeed,
    SourceEndpoint, SourceHttpClient, SourceWait, TreasuryTenor, UsMacroClient,
    build_treasury_yield_url, kst_date, parse_treasury_yield_xml,
};

use crate::cli::FeedsOptions;
use crate::env::{CollectEnvVar, EnvSource};
use crate::exit::CollectExit;
pub use crate::feeds_records::source_name;
use crate::feeds_records::{FeedFailure, FeedNote, Idle, Line, Row, macro_record};
use crate::feeds_sources::{DartApiFeed, DartRssFeed, KindFeed, Ledger, Sidecar, Watched, fetched};
use crate::feeds_store::{Arrival, Arrivals, FileStatuses, Relabelled};
use crate::notion::{CollectPlatform, WallClock};
use crate::secret_store::EnvSecretStore;
use crate::toss::{Placement, placement};
use crate::toss_records::OutFile;
use crate::toss_store::{Completeness, Counts, Store, damaged_state, prepare_dir};
use crate::toss_support::LiveClock;
use crate::write_line;

const MACRO_DAYS: u64 = 30;
const LOCK_FILE: &str = ".feeds.lock";
const LOCK_MODE: u32 = 0o600;
const PRESS: [PressMacroSource; 5] = [
    PressMacroSource::Hankyung,
    PressMacroSource::Maekyung,
    PressMacroSource::Yonhap,
    PressMacroSource::BankOfKorea,
    PressMacroSource::FederalReserve,
];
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

struct Kit<'a> {
    client: Arc<SourceHttpClient>,
    clock: &'a LiveClock,
    events: EventBus,
    statuses: &'a FileStatuses,
    keys: Keys,
    today: CalendarDate,
    since: CalendarDate,
}

impl Kit<'_> {
    async fn record(&self, source: DataSource, attempt: SourceAttemptOutcome, row: &mut Row) {
        match RecordSourceStatus::new(self.statuses, self.clock, &self.events)
            .record(source, attempt)
            .await
        {
            Ok(_report) => {}
            Err(_error) => row.fail(FeedFailure::Storage),
        }
    }
}

const fn schema() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Schema)
}

async fn run<F: NewsFeed, S: SourceStatusRepository>(
    kit: &Kit<'_>,
    feed: &F,
    sidecar: &Sidecar,
    statuses: &S,
) -> (Result<FeedRound, SystemPortError>, Vec<Arrival>) {
    let arrivals = Arrivals::default();
    let round = CollectFeed::new(&arrivals, statuses, kit.clock, &kit.events)
        .with_times(&arrivals)
        .collect(&Watched::new(feed, sidecar), FeedCursor::Start)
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
    for (note, count) in ledger.notes {
        row.note(note, count);
    }
    match round.map(|found| found.outcome) {
        Ok(
            FeedRoundOutcome::Collected | FeedRoundOutcome::NoData | FeedRoundOutcome::SourceFailed,
        ) => {}
        Ok(FeedRoundOutcome::NotConfigured) => row.fail(FeedFailure::NotConfigured),
        Err(_error) => row.fail(FeedFailure::Storage),
    }
    row.take_arrivals(arrivals, &ledger.facts);
    row
}

async fn kind_row(kit: &Kit<'_>) -> Row {
    let sidecar = Sidecar::default();
    let feed = KindFeed {
        client: &kit.client,
        sidecar: &sidecar,
    };
    let (round, arrivals) = run(kit, &feed, &sidecar, kit.statuses).await;
    let row = Row::new(DataSource::KindDisclosure, OutFile::Disclosure);
    finish(row, round, arrivals, sidecar.into_ledger())
}

async fn dart_api_row(kit: &Kit<'_>, key: Arc<SecretValue>) -> Row {
    let sidecar = Sidecar::default();
    let feed = DartApiFeed {
        dart: DartDisclosureClient::new(Arc::clone(&kit.client), Some(key)),
        client: &kit.client,
        today: kit.today,
        sidecar: &sidecar,
    };
    let (round, arrivals) = run(kit, &feed, &sidecar, kit.statuses).await;
    let row = Row::new(DataSource::DartDisclosureApi, OutFile::Disclosure);
    finish(row, round, arrivals, sidecar.into_ledger())
}

async fn dart_rss_row(kit: &Kit<'_>) -> Row {
    let sidecar = Sidecar::default();
    let feed = DartRssFeed {
        client: &kit.client,
        sidecar: &sidecar,
    };
    let statuses = Relabelled {
        inner: kit.statuses,
        shown: DataSource::DartDisclosureRss,
    };
    let (round, arrivals) = run(kit, &feed, &sidecar, &statuses).await;
    let row = Row::new(DataSource::DartDisclosureRss, OutFile::Disclosure);
    finish(row, round, arrivals, sidecar.into_ledger())
}

async fn dart_rows(kit: &Kit<'_>) -> [Row; 2] {
    if let Some(key) = kit.keys.dart.clone() {
        let api = dart_api_row(kit, key).await;
        let rss = Row::idle(
            DataSource::DartDisclosureRss,
            OutFile::Disclosure,
            Idle::ReplacedByApi,
        );
        return [api, rss];
    }
    let mut api = Row::idle(
        DataSource::DartDisclosureApi,
        OutFile::Disclosure,
        Idle::MissingKey(CollectEnvVar::DartApiKey),
    );
    kit.record(
        DataSource::DartDisclosureApi,
        SourceAttemptOutcome::NotConfigured,
        &mut api,
    )
    .await;
    [api, dart_rss_row(kit).await]
}

async fn press_row(kit: &Kit<'_>, press: PressMacroSource) -> Row {
    let sidecar = Sidecar::default();
    let feed = RssNewsFeed::new(Arc::clone(&kit.client), press);
    let source = feed_data_source(&FeedSource::News(press.news_source()));
    let (round, arrivals) = run(kit, &feed, &sidecar, kit.statuses).await;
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

type Answer = Result<DataAvailability<Vec<MacroObservation>>, InformationError>;

struct Tally {
    row: Row,
    answered: usize,
    error: Option<InformationError>,
}

impl Tally {
    const fn new(source: DataSource) -> Self {
        Self {
            row: Row::new(source, OutFile::MacroObservation),
            answered: 0,
            error: None,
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
            Ok(DataAvailability::NotConfigured) => {
                self.row.fail(FeedFailure::NotConfigured);
                Flow::Stop
            }
            Err(error) => {
                self.row.fail(FeedFailure::from(error));
                self.error = Some(error);
                match error {
                    InformationError::InvalidCredential(_) => Flow::Stop,
                    InformationError::Unavailable(_) | InformationError::InvalidResponse(_) => {
                        Flow::Continue
                    }
                }
            }
        }
    }

    async fn close(mut self, kit: &Kit<'_>) -> Row {
        if self.error.is_some() && self.answered > 0 {
            self.row.fail(FeedFailure::Partial);
        }
        let attempt = match (self.error, self.row.records.is_empty()) {
            (Some(error), _) => SourceAttemptOutcome::Failed(error),
            (None, false) => SourceAttemptOutcome::Succeeded,
            (None, true) => SourceAttemptOutcome::NoData,
        };
        kit.record(self.row.source, attempt, &mut self.row).await;
        self.row
    }
}

async fn fred_row(kit: &Kit<'_>) -> Row {
    let Some(key) = kit.keys.fred.clone() else {
        let mut row = Row::idle(
            DataSource::Fred,
            OutFile::MacroObservation,
            Idle::MissingKey(CollectEnvVar::FredApiKey),
        );
        kit.record(
            DataSource::Fred,
            SourceAttemptOutcome::NotConfigured,
            &mut row,
        )
        .await;
        return row;
    };
    let series_client = UsMacroClient::new(Arc::clone(&kit.client), Some(key));
    let mut tally = Tally::new(DataSource::Fred);
    for series in FredSeries::ALL {
        let answer = match MacroSeriesId::try_new(series.series_id()) {
            Ok(id) => series_client.daily_values(&id, kit.since, kit.today).await,
            Err(_error) => Err(schema()),
        };
        match tally.absorb(answer) {
            Flow::Continue => {}
            Flow::Stop => break,
        }
    }
    tally.close(kit).await
}

async fn treasury_row(kit: &Kit<'_>) -> Row {
    let mut tally = Tally::new(DataSource::UsTreasury);
    for year in *kit.since.year().as_i32()..=*kit.today.year().as_i32() {
        let url = build_treasury_yield_url(CalendarYear::new(year));
        let answers = match fetched(&kit.client, HttpDataSource::UsTreasury, &url).await {
            Ok(Some(payload)) => TreasuryTenor::ALL
                .into_iter()
                .map(|tenor| {
                    parse_treasury_yield_xml(payload.body(), tenor, kit.since, kit.today)
                        .map(DataAvailability::Available)
                })
                .collect(),
            Ok(None) => vec![Ok(DataAvailability::NoData)],
            Err(error) => vec![Err(error)],
        };
        for answer in answers {
            match tally.absorb(answer) {
                Flow::Continue | Flow::Stop => {}
            }
        }
    }
    tally.close(kit).await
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

fn store_rows(dir: &Path, rows: &mut [Row]) -> Vec<Counts> {
    let mut store = Store::open(dir);
    let mut counts = Vec::new();
    for row in rows.iter_mut() {
        if row.idle.is_some() {
            counts.push(Counts::default());
            continue;
        }
        let before = store.repaired(row.file);
        match store.save(
            row.file,
            &row.records,
            Completeness::Partial,
            &BTreeSet::new(),
        ) {
            Ok(found) => counts.push(found),
            Err(_error) => {
                row.fail(FeedFailure::Storage);
                counts.push(Counts::default());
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

fn report<Out: Write>(out: &mut Out, rows: &[Row], counts: &[Counts], repairs: usize) -> bool {
    let lines = rows.iter().zip(counts).map(|(row, found)| {
        Line {
            row,
            added: found.added,
            present: found.present,
        }
        .to_string()
    });
    let status = (repairs > 0).then(|| format!("수집 상태: 손상 복구 {repairs}"));
    lines
        .chain(status)
        .all(|text| writeln!(out, "{text}").is_ok())
}

struct Opened {
    statuses: FileStatuses,
    damaged: usize,
    client: Arc<SourceHttpClient>,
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
    let client = SourceHttpClient::new(
        prepared.runtime.endpoint,
        Arc::new(clock.clone()),
        Arc::clone(&prepared.runtime.wait),
        None,
    )
    .map_err(|_error| unavailable)?;
    let statuses = FileStatuses::open(&prepared.out_dir).map_err(|_error| unreadable)?;
    let damaged = damaged_state(&prepared.out_dir).map_err(|_error| unreadable)?;
    Ok(Opened {
        statuses,
        damaged,
        client: Arc::new(client),
        keys,
    })
}

pub(crate) fn feeds_collect<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &FeedsOptions,
    (env, platform): (&E, &P),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    let prepared = match prepare(options, platform, err) {
        Ok(prepared) => prepared,
        Err(exit) => return exit,
    };
    let _lock = match hold(&prepared.out_dir, err) {
        Ok(file) => file,
        Err(exit) => return exit,
    };
    let Some((since, today)) = window(prepared.started) else {
        return fail(
            err,
            "시스템 시계를 읽지 못했습니다.",
            CollectExit::ClockUnavailable,
        );
    };
    let clock = LiveClock::new(Arc::clone(&prepared.runtime.clock), prepared.started);
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_error) => {
            return fail(
                err,
                "공시·뉴스·거시 수집을 실행할 환경을 준비하지 못했습니다.",
                CollectExit::RuntimeUnavailable,
            );
        }
    };
    let opened = match open(env, &prepared, &clock, &runtime) {
        Ok(opened) => opened,
        Err((message, exit)) => return fail(err, message, exit),
    };
    let kit = Kit {
        client: opened.client,
        clock: &clock,
        events: EventBus::default(),
        statuses: &opened.statuses,
        keys: opened.keys,
        today,
        since,
    };
    let mut rows = runtime.block_on(gather(&kit));
    let counts = store_rows(&prepared.out_dir, &mut rows);
    if opened.statuses.commit().is_err() {
        storage_failed(&mut rows);
    }
    let repairs = opened.statuses.repairs().0.saturating_add(opened.damaged);
    if !report(out, &rows, &counts, repairs) {
        write_line(err, "표준 출력에 결과를 기록하지 못했습니다.");
        return CollectExit::OutputFailed;
    }
    verdict(&rows)
}
