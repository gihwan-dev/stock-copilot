use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use application::{
    Clock, CollectBatch, CollectSink, LoadOutcome, LoadReport, RunOutcome, TableCounts,
    load_collected,
};
use domain::Timestamp;
use notion_sink::{NotionEndpoint, NotionSink, NotionToken, PaceClock};

use crate::cli::{NotionInitOptions, NotionLoadOptions};
use crate::config::{ConfigError, default_path, read_config};
use crate::env::{CollectEnvVar, EnvSource};
use crate::exit::CollectExit;
use crate::records::parse_jsonl;
use crate::secret_store::EnvSecretStore;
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfflinePlatform;

impl CollectPlatform for OfflinePlatform {
    fn notion_runtime(&self) -> Option<NotionRuntime> {
        None
    }
}

struct Context {
    sink: NotionSink,
    clock: Arc<dyn WallClock>,
    runtime: tokio::runtime::Runtime,
}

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

fn context<E: EnvSource, P: CollectPlatform, Err: Write>(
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
    Ok(Context {
        sink,
        clock: services.clock,
        runtime,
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
    match context
        .runtime
        .block_on(context.sink.prepare_tables(options.target))
    {
        Ok(tables) => {
            if writeln!(
                out,
                "노션 DB: 새로 만든 것 {}개, 있던 것 {}개",
                tables.created, tables.existing
            )
            .is_ok()
            {
                CollectExit::Success
            } else {
                fail(
                    err,
                    "표준 출력에 결과를 기록하지 못했습니다.",
                    CollectExit::OutputFailed,
                )
            }
        }
        Err(failure) => fail(err, &failure.to_string(), CollectExit::NotionFailed),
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
    outcome: &LoadOutcome,
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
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
    match report.outcome() {
        RunOutcome::Succeeded => CollectExit::Success,
        RunOutcome::PartiallyFailed | RunOutcome::Failed => fail(
            err,
            "일부 행을 적재하지 못했습니다. 같은 입력으로 다시 실행하면 빠진 행만 채웁니다.",
            CollectExit::LoadPartiallyFailed,
        ),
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
    finish(&outcome, out, err)
}
