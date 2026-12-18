use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use application::{
    Clock, CollectBatch, CollectRecord, CollectSink, LoadOutcome, LoadReport, PreparedTables,
    RowCount, RunOutcome, RunRecord, SinkFailure, SinkTable, SinkTarget, TableCounts, TableLoad,
    load_collected,
};
use domain::Timestamp;
use notion_sink::{
    DashboardPrepared, NotionEndpoint, NotionSink, NotionToken, PaceClock, SummaryLines,
    outgoing_texts,
};

use crate::account_guard::{AccountNumbers, Mention, Origin, guard_shape};
use crate::cli::{NotionInitOptions, NotionLoadFromOptions, NotionLoadOptions};
use crate::config::{ConfigError, default_path, read_config};
use crate::dashboard::{
    BlockResult, DashboardPlan, Health, Held as BlockHeld, block_message, dashboard_entry, health,
    note, prepared_messages, summary_lines,
};
use crate::env::{CollectEnvVar, EnvSource};
use crate::exit::CollectExit;
use crate::records::{parse_jsonl, parse_line};
use crate::secret_store::EnvSecretStore;
use crate::sync_report::{DashboardEntry, FileCount, LoadParts, TablesPrepared};
use crate::toss_records::{OutFile, kst_instant};
use crate::write_line;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockUnavailable;

pub trait WallClock: Send + Sync {
    fn read(&self) -> Result<Timestamp, ClockUnavailable>;
}

struct RunClock(Timestamp);

impl Clock for RunClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

pub struct NotionRuntime {
    pub home: Option<PathBuf>,
    pub clock: Arc<dyn WallClock>,
    pub pace: Arc<dyn PaceClock>,
    pub endpoint: NotionEndpoint,
}

impl fmt::Debug for NotionRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NotionRuntime")
    }
}

pub trait CollectPlatform {
    fn notion_runtime(&self) -> Option<NotionRuntime>;

    fn toss_runtime(&self) -> Option<crate::toss::TossRuntime> {
        None
    }

    fn feeds_runtime(&self) -> Option<crate::feeds::FeedsRuntime> {
        None
    }

    fn view_log(&self) -> Option<PathBuf> {
        None
    }

    fn home(&self) -> Option<PathBuf> {
        let runtime = self.notion_runtime()?;
        runtime.home
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfflinePlatform;

impl CollectPlatform for OfflinePlatform {
    fn notion_runtime(&self) -> Option<NotionRuntime> {
        None
    }
}

pub(crate) struct Context {
    pub(crate) clock: Arc<dyn WallClock>,
    sink: NotionSink,
    runtime: tokio::runtime::Runtime,
    view_log: Option<PathBuf>,
}

const FOLDER_FILES: [OutFile; 8] = [
    OutFile::CurrentHoldings,
    OutFile::HoldingSnapshot,
    OutFile::AccountSummary,
    OutFile::Transaction,
    OutFile::TransactionCancel,
    OutFile::DailyPrice,
    OutFile::Disclosure,
    OutFile::News,
];

fn fail<Err: Write>(err: &mut Err, message: &str, exit: CollectExit) -> CollectExit {
    write_line(err, message);
    exit
}

fn token<E: EnvSource, Err: Write>(env: &E, err: &mut Err) -> Result<NotionToken, CollectExit> {
    let variable = CollectEnvVar::NotionToken;
    let missing = format!(
        "노션 통합 토큰 {variable}가 없거나 쓸 수 없습니다. `secret run {}={variable} -- stock-collect …`로 넘기세요.",
        variable.keychain_name()
    );
    EnvSecretStore::notion_from_env(env)
        .notion_token()
        .and_then(|value| NotionToken::new(value).ok())
        .ok_or_else(|| fail(err, &missing, CollectExit::NotionTokenMissing))
}

fn config_path(explicit: Option<&Path>, home: Option<&Path>) -> Result<PathBuf, ConfigError> {
    match (explicit, home) {
        (Some(path), _) => Ok(path.to_path_buf()),
        (None, Some(folder)) => Ok(default_path(folder)),
        (None, None) => Err(ConfigError::HomeUnknown),
    }
}

pub(crate) fn context<E: EnvSource, P: CollectPlatform, Err: Write>(
    env: &E,
    platform: &P,
    config: Option<&Path>,
    err: &mut Err,
) -> Result<Context, CollectExit> {
    let token = token(env, err)?;
    let unavailable = "노션 적재를 실행할 환경을 준비하지 못했습니다.";
    let Some(services) = platform.notion_runtime() else {
        return Err(fail(err, unavailable, CollectExit::RuntimeUnavailable));
    };
    let pages = config_path(config, services.home.as_deref())
        .and_then(|path| read_config(&path))
        .map_err(|error| fail(err, &error.to_string(), CollectExit::ConfigInvalid))?;
    let sink = NotionSink::new(&services.endpoint, &token, pages, services.pace)
        .map_err(|_error| fail(err, unavailable, CollectExit::RuntimeUnavailable))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_error| fail(err, unavailable, CollectExit::RuntimeUnavailable))?;
    let view_log = platform.view_log();
    if view_log.is_some() {
        runtime.block_on(sink.keep_view_notes());
    }
    Ok(Context {
        sink,
        clock: services.clock,
        runtime,
        view_log,
    })
}

pub(crate) fn notion_init<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &NotionInitOptions,
    (env, platform): (&E, &P),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    let context = match context(env, platform, options.config.as_deref(), err) {
        Ok(context) => context,
        Err(exit) => return exit,
    };
    prepare(&context, (options.target, Mistypes::Report), out, err).exit
}

fn write_tables<Out: Write>(tables: &PreparedTables, out: &mut Out) -> std::io::Result<()> {
    writeln!(
        out,
        "노션 DB: 새로 만든 것 {}개, 있던 것 {}개",
        tables.created, tables.existing
    )?;
    if tables.renamed > RowCount::default() {
        writeln!(out, "노션 DB 열 이름 바꿈: {}개", tables.renamed)?;
    }
    if tables.added > RowCount::default() {
        writeln!(out, "노션 DB 열 추가: {}개", tables.added)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Readiness {
    Loadable,
    Unloadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mistypes {
    Report,
    Defer,
}

fn mistyped_line(table: SinkTable) -> String {
    format!(
        "노션 DB '{table}'의 열을 점검하다 멈췄습니다. {} 이 표에는 싣지 않습니다.",
        SinkFailure::ColumnTypeMismatch
    )
}

fn unchecked_line(table: SinkTable, failure: SinkFailure, mistypes: Mistypes) -> Option<String> {
    match (failure, mistypes) {
        (SinkFailure::ColumnTypeMismatch, Mistypes::Report) => Some(mistyped_line(table)),
        (SinkFailure::ColumnTypeMismatch, Mistypes::Defer) => None,
        (
            SinkFailure::Unauthorized
            | SinkFailure::ParentNotFound
            | SinkFailure::TablesMissing
            | SinkFailure::RateLimited
            | SinkFailure::ServiceTrouble
            | SinkFailure::Unreachable
            | SinkFailure::Rejected
            | SinkFailure::InvalidResponse
            | SinkFailure::DuplicateTables
            | SinkFailure::InvalidRecord,
            _,
        ) => Some(format!(
            "노션 DB '{table}'의 열을 점검하지 못했습니다. {failure} 다시 실행하면 마저 점검합니다."
        )),
    }
}

fn prepared_exit<Err: Write>(
    tables: &PreparedTables,
    mistypes: Mistypes,
    err: &mut Err,
) -> CollectExit {
    for (table, failure) in &tables.uncreated {
        write_line(
            err,
            &format!(
                "노션 DB '{table}'를 만들지 못했습니다. {failure} 다시 실행하면 마저 만듭니다."
            ),
        );
    }
    tables
        .unchecked
        .iter()
        .filter_map(|(table, failure)| unchecked_line(*table, *failure, mistypes))
        .for_each(|line| write_line(err, &line));
    for (table, failure) in &tables.unrenamed {
        write_line(
            err,
            &format!(
                "노션 DB '{table}'의 열 이름을 바꾸지 못했습니다. {failure} 다시 실행하면 마저 바꿉니다."
            ),
        );
    }
    for (table, failure) in &tables.unadded {
        write_line(
            err,
            &format!(
                "노션 DB '{table}'에 새 열을 추가하지 못했습니다. {failure} 다시 실행하면 마저 추가합니다."
            ),
        );
    }
    if tables.unrenamed.is_empty()
        && tables.unadded.is_empty()
        && tables.unchecked.is_empty()
        && tables.uncreated.is_empty()
    {
        CollectExit::Success
    } else {
        CollectExit::NotionFailed
    }
}

#[derive(Debug)]
pub(crate) struct Prepared {
    pub(crate) exit: CollectExit,
    pub(crate) readiness: Readiness,
    pub(crate) dashboard: Option<DashboardPrepared>,
    pub(crate) tables: Option<TablesPrepared>,
}

fn dashboard_exit<Err: Write>(prepared: &DashboardPrepared, err: &mut Err) -> CollectExit {
    let messages = prepared_messages(prepared);
    for message in &messages {
        write_line(err, message);
    }
    if messages.is_empty() {
        CollectExit::Success
    } else {
        CollectExit::NotionFailed
    }
}

fn write_view_notes<Err: Write>(context: &Context, err: &mut Err) {
    let Some(path) = context.view_log.as_deref() else {
        return;
    };
    let notes = context.runtime.block_on(context.sink.take_view_notes());
    let text: String = notes
        .iter()
        .flat_map(|line| [line.as_str(), "\n"])
        .collect();
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    if written.is_err() {
        write_line(err, "대시보드 보기 진단 기록을 쓰지 못했습니다.");
    }
}

pub(crate) fn prepare<Out: Write, Err: Write>(
    context: &Context,
    (target, mistypes): (SinkTarget, Mistypes),
    out: &mut Out,
    err: &mut Err,
) -> Prepared {
    let unloadable = |exit, tables| Prepared {
        exit,
        readiness: Readiness::Unloadable,
        dashboard: None,
        tables,
    };
    match context
        .runtime
        .block_on(context.sink.prepare_tables(target))
    {
        Ok(tables) => {
            if write_tables(&tables, out).is_err() {
                return unloadable(
                    fail(
                        err,
                        "표준 출력에 결과를 기록하지 못했습니다.",
                        CollectExit::OutputFailed,
                    ),
                    Some(TablesPrepared::from(&tables)),
                );
            }
            let exit = prepared_exit(&tables, mistypes, err);
            let dashboard = context
                .runtime
                .block_on(context.sink.prepare_dashboard(target));
            write_view_notes(context, err);
            let shown = dashboard_exit(&dashboard, err);
            Prepared {
                exit: match standing(exit) {
                    Standing::Clean => shown,
                    Standing::OutputLost | Standing::Troubled => exit,
                },
                readiness: Readiness::Loadable,
                dashboard: Some(dashboard),
                tables: Some(TablesPrepared::from(&tables)),
            }
        }
        Err(failure) => unloadable(
            fail(err, &failure.to_string(), CollectExit::NotionFailed),
            None,
        ),
    }
}

fn read_input<Err: Write>(path: &Path, err: &mut Err) -> Result<CollectBatch, CollectExit> {
    let text = std::fs::read_to_string(path).map_err(|_error| {
        fail(
            err,
            "입력 파일을 읽지 못했습니다.",
            CollectExit::InputInvalid,
        )
    })?;
    parse_jsonl(&text).map_err(|error| fail(err, &error.to_string(), CollectExit::InputInvalid))
}

fn counts_line(counts: &TableCounts) -> String {
    format!(
        "추가 {}, 갱신 {}, 건너뜀 {}, 실패 {}, 보관 {}, 중복 정리 {}",
        counts.added,
        counts.updated,
        counts.skipped,
        counts.failed,
        counts.archived,
        counts.deduplicated
    )
}

fn write_report<Out: Write>(report: &LoadReport, out: &mut Out) -> std::io::Result<()> {
    writeln!(out, "노션 적재 결과")?;
    for row in &report.tables {
        writeln!(out, "  {}: {}", row.table, counts_line(&row.counts))?;
    }
    writeln!(out, "  합계: {}", counts_line(&report.totals()))
}

fn finish<Out: Write, Err: Write>(
    (outcome, held): (&LoadOutcome, RowCount),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    for table in &outcome.mistyped {
        write_line(err, &mistyped_line(*table));
    }
    let report = match &outcome.load {
        Ok(report) => report,
        Err(failure) => {
            if outcome.run_log.is_err() {
                write_line(err, "실행 기록도 남기지 못했습니다.");
            }
            return fail(err, &failure.to_string(), CollectExit::NotionFailed);
        }
    };
    if write_report(report, out).is_err() {
        return fail(
            err,
            "표준 출력에 결과를 기록하지 못했습니다.",
            CollectExit::OutputFailed,
        );
    }
    if let Err(failure) = &outcome.run_log {
        let message = format!("실행 기록을 남기지 못했습니다. {failure}");
        return fail(err, &message, CollectExit::NotionFailed);
    }
    let elsewhere = report
        .tables
        .iter()
        .filter(|row| !outcome.mistyped.contains(&row.table))
        .fold(RowCount::default(), |sum, row| sum.plus(row.counts.failed));
    match report.outcome() {
        RunOutcome::Succeeded => CollectExit::Success,
        RunOutcome::PartiallyFailed | RunOutcome::Failed if elsewhere > held => fail(
            err,
            "일부 행을 적재하지 못했습니다. 같은 입력으로 다시 실행하면 빠진 행만 채웁니다.",
            CollectExit::LoadPartiallyFailed,
        ),
        RunOutcome::PartiallyFailed | RunOutcome::Failed if outcome.mistyped.is_empty() => fail(
            err,
            "일부 레코드를 노션에 보내지 않았습니다.",
            CollectExit::LoadPartiallyFailed,
        ),
        RunOutcome::PartiallyFailed | RunOutcome::Failed => CollectExit::LoadPartiallyFailed,
    }
}

pub(crate) fn notion_load<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &NotionLoadOptions,
    (env, platform): (&E, &P),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    let context = match context(env, platform, options.config.as_deref(), err) {
        Ok(context) => context,
        Err(exit) => return exit,
    };
    let batch = match read_input(&options.input, err) {
        Ok(batch) => batch,
        Err(exit) => return exit,
    };
    let Ok(started) = context.clock.read() else {
        return fail(
            err,
            "시스템 시계를 읽지 못해 실행 기록 시각을 정할 수 없습니다. 적재하지 않았습니다.",
            CollectExit::ClockUnavailable,
        );
    };
    let outcome = context.runtime.block_on(load_collected(
        &context.sink,
        &RunClock(started),
        options.target,
        &batch,
    ));
    finish((&outcome, RowCount::default()), out, err)
}

#[derive(Debug, Default)]
struct Gathered {
    records: Vec<CollectRecord>,
    files: usize,
    unreadable: BTreeMap<OutFile, usize>,
}

impl Gathered {
    fn unreadable(&mut self, file: OutFile, count: usize) {
        let total = self.unreadable.entry(file).or_insert(0);
        *total = total.saturating_add(count);
    }

    fn read(&mut self, folder: &Path, file: OutFile) {
        let text = match std::fs::read_to_string(folder.join(file.file_name())) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_error) => {
                self.unreadable(file, 1);
                return;
            }
        };
        self.files = self.files.saturating_add(1);
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            match parse_line(line, index.saturating_add(1)) {
                Ok(record) => match record_kind(&record).cmp(&file) {
                    Ordering::Equal => self.records.push(record),
                    Ordering::Less | Ordering::Greater => self.unreadable(file, 1),
                },
                Err(_) => self.unreadable(file, 1),
            }
        }
    }
}

const fn record_kind(record: &CollectRecord) -> OutFile {
    match record {
        CollectRecord::CurrentHoldings(_) => OutFile::CurrentHoldings,
        CollectRecord::HoldingSnapshot(_) => OutFile::HoldingSnapshot,
        CollectRecord::Transaction(_) => OutFile::Transaction,
        CollectRecord::TransactionCancel(_) => OutFile::TransactionCancel,
        CollectRecord::DailyPrice(_) => OutFile::DailyPrice,
        CollectRecord::Disclosure(_) => OutFile::Disclosure,
        CollectRecord::News(_) => OutFile::News,
        CollectRecord::AccountSummary(_) => OutFile::AccountSummary,
    }
}

const fn origin(record: &CollectRecord) -> Origin {
    match record {
        CollectRecord::CurrentHoldings(_)
        | CollectRecord::HoldingSnapshot(_)
        | CollectRecord::Transaction(_)
        | CollectRecord::TransactionCancel(_)
        | CollectRecord::DailyPrice(_)
        | CollectRecord::AccountSummary(_) => Origin::Toss,
        CollectRecord::Disclosure(_) | CollectRecord::News(_) => Origin::Feeds,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    Clean,
    OutputLost,
    Troubled,
}

pub(crate) const fn standing(exit: CollectExit) -> Standing {
    match exit {
        CollectExit::Success => Standing::Clean,
        CollectExit::OutputFailed => Standing::OutputLost,
        CollectExit::UsageError
        | CollectExit::RequiredEnvMissing
        | CollectExit::NotionTokenMissing
        | CollectExit::ConfigInvalid
        | CollectExit::InputInvalid
        | CollectExit::NotionFailed
        | CollectExit::LoadPartiallyFailed
        | CollectExit::RuntimeUnavailable
        | CollectExit::ClockUnavailable
        | CollectExit::TossKeysMissing
        | CollectExit::TossLockUnavailable
        | CollectExit::TossFailed
        | CollectExit::FeedsFailed
        | CollectExit::ReportMissing => Standing::Troubled,
    }
}

fn gather(folders: &[PathBuf]) -> Gathered {
    let mut gathered = Gathered::default();
    let mut seen: Vec<&PathBuf> = Vec::new();
    for folder in folders {
        if seen.contains(&folder) {
            continue;
        }
        seen.push(folder);
        for file in FOLDER_FILES {
            gathered.read(folder, file);
        }
    }
    gathered
}

const fn loaded_table(file: OutFile) -> Option<SinkTable> {
    match file {
        OutFile::CurrentHoldings => Some(SinkTable::CurrentHoldings),
        OutFile::HoldingSnapshot => Some(SinkTable::HoldingSnapshots),
        OutFile::AccountSummary => Some(SinkTable::AccountSummaries),
        OutFile::Transaction | OutFile::TransactionCancel => Some(SinkTable::Transactions),
        OutFile::DailyPrice => Some(SinkTable::DailyPrices),
        OutFile::Disclosure => Some(SinkTable::Disclosures),
        OutFile::News => Some(SinkTable::News),
        OutFile::Account
        | OutFile::Instrument
        | OutFile::MarketCalendar
        | OutFile::MacroObservation => None,
    }
}

#[derive(Debug, Default)]
struct Held {
    tables: BTreeMap<SinkTable, usize>,
    dropped: usize,
}

fn summaries_of(records: &[CollectRecord]) -> Vec<CollectRecord> {
    records
        .iter()
        .filter(|record| record.table() == SinkTable::AccountSummaries)
        .cloned()
        .collect()
}

impl Held {
    fn unread(unreadable: &BTreeMap<OutFile, usize>) -> Self {
        let mut held = Self::default();
        for (file, count) in unreadable {
            if let Some(table) = loaded_table(*file) {
                held.add(table, *count);
            }
        }
        held
    }

    fn add(&mut self, table: SinkTable, count: usize) {
        let total = self.tables.entry(table).or_insert(0);
        *total = total.saturating_add(count);
    }

    fn outside(&self, skipped: &BTreeSet<SinkTable>) -> RowCount {
        RowCount::new(
            self.tables
                .iter()
                .filter(|(table, _count)| !skipped.contains(*table))
                .fold(0_usize, |sum, (_table, count)| sum.saturating_add(*count)),
        )
    }

    fn merged_into(&self, report: LoadReport) -> LoadReport {
        let mut counts: BTreeMap<SinkTable, TableCounts> = report
            .tables
            .into_iter()
            .map(|row| (row.table, row.counts))
            .collect();
        for (table, count) in &self.tables {
            let entry = counts.entry(*table).or_default();
            entry.failed = entry.failed.plus(RowCount::new(*count));
        }
        LoadReport {
            tables: SinkTable::LOADED
                .into_iter()
                .filter_map(|table| {
                    counts.remove(&table).map(|found| TableLoad {
                        table,
                        counts: found,
                    })
                })
                .collect(),
        }
    }
}

fn screened(
    records: Vec<CollectRecord>,
    guard: Option<&AccountNumbers>,
    held: &mut Held,
) -> Vec<CollectRecord> {
    let Some(numbers) = guard else {
        return records;
    };
    let mut kept = Vec::new();
    for record in records {
        let texts = outgoing_texts(&record);
        let shaped = texts
            .iter()
            .map(|found| (guard_shape(found.shape), found.text.as_str()));
        match numbers.mentions_any(shaped, origin(&record)) {
            Mention::Clear => kept.push(record),
            Mention::Found => {
                held.dropped = held.dropped.saturating_add(1);
                held.add(record.table(), 1);
            }
        }
    }
    kept
}

fn write_held_back<Out: Write>(
    unreadable: &BTreeMap<OutFile, usize>,
    dropped: usize,
    out: &mut Out,
) -> std::io::Result<()> {
    for (file, count) in unreadable {
        writeln!(out, "  읽지 못한 줄: {} {count}", file.file_name())?;
    }
    if dropped > 0 {
        writeln!(out, "  보내지 않음: 계좌번호 일치 {dropped}")?;
    }
    Ok(())
}

#[derive(Debug)]
struct Refresh<'plan> {
    prepared: Option<&'plan DashboardPrepared>,
    lines: Result<SummaryLines, BlockHeld>,
}

#[derive(Debug)]
struct Refreshed {
    block: BlockResult,
    health: Health,
}

async fn refresh_block(
    context: &Context,
    target: SinkTarget,
    refresh: &Refresh<'_>,
) -> BlockResult {
    let ready = refresh
        .prepared
        .and_then(|prepared| prepared.page.ok().map(|_made| ()));
    match (ready, &refresh.lines) {
        (None, _) => BlockResult::Unprepared,
        (Some(()), Err(held)) => BlockResult::Held(*held),
        (Some(()), Ok(lines)) => match context.sink.refresh_summary(target, lines).await {
            Ok(()) => BlockResult::Refreshed,
            Err(failure) => BlockResult::Failed(failure),
        },
    }
}

const fn run_outcome(outcome: RunOutcome, refreshed: Option<&Refreshed>) -> RunOutcome {
    match (outcome, refreshed) {
        (
            RunOutcome::Succeeded,
            Some(Refreshed {
                health: Health::Troubled,
                ..
            }),
        ) => RunOutcome::PartiallyFailed,
        (
            RunOutcome::Succeeded | RunOutcome::PartiallyFailed | RunOutcome::Failed,
            Some(_) | None,
        ) => outcome,
    }
}

fn refresh_of<'plan>(
    plan: &'plan DashboardPlan<'_>,
    (summaries, guard): (&[CollectRecord], Option<&AccountNumbers>),
    started: Timestamp,
) -> Refresh<'plan> {
    Refresh {
        prepared: plan.prepared.as_ref(),
        lines: kst_instant(started).map_or(Err(BlockHeld::Unshaped), |at| {
            summary_lines(summaries, plan.accounts, &at, guard)
        }),
    }
}

fn load_with_held(
    context: &Context,
    (target, started): (SinkTarget, Timestamp),
    (batch, held): (&CollectBatch, &Held),
    refresh: Option<&Refresh<'_>>,
) -> (LoadOutcome, Option<Refreshed>) {
    context.runtime.block_on(async {
        let load = context
            .sink
            .load_records(target, batch)
            .await
            .map(|report| held.merged_into(report));
        let refreshed = match refresh {
            Some(found) => {
                let block = refresh_block(context, target, found).await;
                Some(Refreshed {
                    block,
                    health: health(found.prepared, block),
                })
            }
            None => None,
        };
        let (outcome, report) = match &load {
            Ok(report) => (report.outcome(), report.clone()),
            Err(_failure) => (RunOutcome::Failed, LoadReport::default()),
        };
        let run = RunRecord {
            at: started,
            target,
            outcome: run_outcome(outcome, refreshed.as_ref()),
            report,
        };
        let noted = match (refresh, refreshed.as_ref()) {
            (Some(found), Some(done)) => Some(note(found.prepared, done.block)),
            (Some(_) | None, _) => None,
        };
        let run_log = context
            .sink
            .record_run_noted(target, &run, noted.as_deref())
            .await;
        let mistyped = context.sink.mistyped_tables(target).await;
        (
            LoadOutcome {
                load,
                run_log,
                mistyped,
            },
            refreshed,
        )
    })
}

fn dashboard_finish<Out: Write, Err: Write>(
    (exit, refresh, refreshed): (CollectExit, Option<&Refresh<'_>>, Option<&Refreshed>),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    let (Some(found), Some(done)) = (refresh, refreshed) else {
        return exit;
    };
    if writeln!(out, "  {}", note(found.prepared, done.block)).is_err() {
        return fail(
            err,
            "표준 출력에 결과를 기록하지 못했습니다.",
            CollectExit::OutputFailed,
        );
    }
    if let Some(message) = block_message(done.block) {
        write_line(err, &message);
    }
    match (standing(exit), done.health) {
        (Standing::Clean, Health::Troubled) => CollectExit::LoadPartiallyFailed,
        (
            Standing::Clean | Standing::OutputLost | Standing::Troubled,
            Health::Whole | Health::Troubled,
        ) => exit,
    }
}

pub(crate) fn load_folders<Out: Write, Err: Write>(
    context: &Context,
    target: SinkTarget,
    (folders, guard, plan): (
        &[PathBuf],
        Option<&AccountNumbers>,
        Option<&DashboardPlan<'_>>,
    ),
    out: &mut Out,
    err: &mut Err,
) -> Loaded {
    let Gathered {
        records: found,
        files,
        unreadable,
    } = gather(folders);
    if files == 0 && unreadable.is_empty() {
        return fail(
            err,
            "폴더에 노션에 넣을 파일이 없습니다. toss 또는 feeds 출력 폴더를 주세요.",
            CollectExit::InputInvalid,
        )
        .into();
    }
    let mut held = Held::unread(&unreadable);
    let records = screened(found, guard, &mut held);
    let summaries = summaries_of(&records);
    let batch = match CollectBatch::try_new(records) {
        Ok(batch) => batch,
        Err(error) => {
            return fail(
                err,
                &format!("{error} 폴더 전체를 적재하지 않았습니다."),
                CollectExit::InputInvalid,
            )
            .into();
        }
    };
    let Ok(started) = context.clock.read() else {
        return fail(
            err,
            "시스템 시계를 읽지 못해 실행 기록 시각을 정할 수 없습니다. 적재하지 않았습니다.",
            CollectExit::ClockUnavailable,
        )
        .into();
    };
    let refresh = plan.map(|planned| refresh_of(planned, (&summaries, guard), started));
    let (outcome, refreshed) = load_with_held(
        context,
        (target, started),
        (&batch, &held),
        refresh.as_ref(),
    );
    let loaded = finish((&outcome, held.outside(&outcome.mistyped)), out, err);
    let exit = dashboard_finish((loaded, refresh.as_ref(), refreshed.as_ref()), out, err);
    let (parts, dashboard) = loaded_parts(
        (outcome.load.ok(), &unreadable, held.dropped),
        refresh.as_ref(),
        refreshed.as_ref(),
    );
    let finished = held_back_exit(exit, (&unreadable, held.dropped), out, err);
    Loaded {
        exit: finished,
        parts: Some(parts),
        dashboard,
    }
}

fn held_back_exit<Out: Write, Err: Write>(
    exit: CollectExit,
    (unreadable, dropped): (&BTreeMap<OutFile, usize>, usize),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    if write_held_back(unreadable, dropped, out).is_err() {
        fail(
            err,
            "표준 출력에 결과를 기록하지 못했습니다.",
            CollectExit::OutputFailed,
        )
    } else {
        match standing(exit) {
            Standing::Clean if dropped > 0 || !unreadable.is_empty() => fail(
                err,
                "일부 레코드를 노션에 보내지 않았습니다.",
                CollectExit::LoadPartiallyFailed,
            ),
            Standing::Clean | Standing::OutputLost | Standing::Troubled => exit,
        }
    }
}

fn loaded_parts(
    (report, unreadable, held_back): (Option<LoadReport>, &BTreeMap<OutFile, usize>, usize),
    refresh: Option<&Refresh<'_>>,
    refreshed: Option<&Refreshed>,
) -> (LoadParts, Option<DashboardEntry>) {
    let parts = LoadParts {
        report,
        unreadable: unreadable
            .iter()
            .map(|(file, count)| FileCount {
                file: file.file_name().to_owned(),
                count: *count,
            })
            .collect(),
        held_back,
    };
    let dashboard = refresh
        .zip(refreshed)
        .map(|(planned, done)| dashboard_entry(planned.prepared, done.block));
    (parts, dashboard)
}

#[derive(Debug)]
pub(crate) struct Loaded {
    pub(crate) exit: CollectExit,
    pub(crate) parts: Option<LoadParts>,
    pub(crate) dashboard: Option<DashboardEntry>,
}

impl From<CollectExit> for Loaded {
    fn from(exit: CollectExit) -> Self {
        Self {
            exit,
            parts: None,
            dashboard: None,
        }
    }
}

pub(crate) fn notion_load_from<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &NotionLoadFromOptions,
    (env, platform): (&E, &P),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    let context = match context(env, platform, options.config.as_deref(), err) {
        Ok(context) => context,
        Err(exit) => return exit,
    };
    load_folders(
        &context,
        options.target,
        (std::slice::from_ref(&options.folder), None, None),
        out,
        err,
    )
    .exit
}
