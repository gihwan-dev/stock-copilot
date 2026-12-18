use std::io::Write;
use std::path::{Path, PathBuf};

use crate::cli::{FeedsOptions, ReportOptions, SyncOptions, TossOptions};
use crate::dashboard::DashboardPlan;
use crate::env::EnvSource;
use crate::exit::CollectExit;
use crate::feeds::feeds_stage;
use crate::notion::{
    CollectPlatform, Context, Mistypes, Readiness, Standing, context, load_folders, prepare,
    standing,
};
use crate::secret_store::{EnvSecretStore, SecretPresence};
use crate::sync_report::{
    FeedsParts, NotionParts, Recorded, StageState, SyncParts, SyncReport, default_report_path,
    deliver, discard_previous, load_entry, show_report,
};
use crate::toss::{Checked, Screen, keys_ready, missing_keys_message, toss_stage};
use crate::toss_records::kst_instant;
use crate::write_line;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    Done,
    Failed,
}

fn heading<Out: Write>(out: &mut Out, title: &str) -> Written {
    match writeln!(out, "{title}") {
        Ok(()) => Written::Done,
        Err(_) => Written::Failed,
    }
}

fn verdict(exits: &[CollectExit], written: &[Written]) -> CollectExit {
    let mut result = CollectExit::Success;
    for exit in exits {
        match standing(*exit) {
            Standing::OutputLost => return CollectExit::OutputFailed,
            Standing::Troubled => result = CollectExit::LoadPartiallyFailed,
            Standing::Clean => {}
        }
    }
    for line in written {
        match line {
            Written::Failed => return CollectExit::OutputFailed,
            Written::Done => {}
        }
    }
    result
}

fn skip_unchecked<Out: Write, Err: Write>(out: &mut Out, err: &mut Err) -> Stages {
    let shown = match writeln!(out, "공시·뉴스·거시: 계좌번호 검사 불가로 건너뜀")
    {
        Ok(()) => CollectExit::LoadPartiallyFailed,
        Err(_) => CollectExit::OutputFailed,
    };
    write_line(
        err,
        "토스 계좌번호를 확인하지 못해 공시·뉴스·거시를 받지 않았고 노션에 아무것도 보내지 않았습니다. 이미 노션에 있는 행은 그대로 둡니다.",
    );
    Stages {
        exits: [
            shown,
            CollectExit::LoadPartiallyFailed,
            CollectExit::LoadPartiallyFailed,
        ],
        feeds: FeedsParts {
            state: StageState::SkippedAccountCheck,
            exit: shown,
            sources: Vec::new(),
            repairs: 0,
        },
        notion: NotionParts {
            state: StageState::SkippedAccountCheck,
            prepare: None,
            load: None,
            dashboard: None,
        },
    }
}

#[derive(Debug)]
struct Stages {
    exits: [CollectExit; 3],
    feeds: FeedsParts,
    notion: NotionParts,
}

fn checked_stages<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &SyncOptions,
    (env, platform): (&E, &P),
    (notion, checked): (&Context, &Checked),
    (out, err): (&mut Out, &mut Err),
) -> Stages {
    let feeds = feeds_stage(
        &FeedsOptions {
            out_dir: options.feeds_dir.clone(),
        },
        (env, platform),
        (out, err),
        Some(&checked.guard),
    );
    let folders: Vec<PathBuf> = [Some(checked.folder.clone()), feeds.folder]
        .into_iter()
        .flatten()
        .collect();
    let prepared = prepare(notion, (options.target, Mistypes::Defer), out, err);
    let loaded = match prepared.readiness {
        Readiness::Loadable => {
            let plan = DashboardPlan {
                prepared: prepared.dashboard,
                accounts: &checked.accounts,
            };
            Some(load_folders(
                notion,
                options.target,
                (&folders, Some(&checked.guard), Some(&plan)),
                out,
                err,
            ))
        }
        Readiness::Unloadable => None,
    };
    let load = loaded.as_ref().map_or(prepared.exit, |found| found.exit);
    let (entry, dashboard) = loaded.map_or((None, None), |found| {
        (
            found.parts.map(|parts| load_entry(found.exit, parts)),
            found.dashboard,
        )
    });
    Stages {
        exits: [feeds.exit, prepared.exit, load],
        feeds: FeedsParts {
            state: StageState::Ran,
            exit: feeds.exit,
            sources: feeds.entries,
            repairs: feeds.repairs,
        },
        notion: NotionParts {
            state: StageState::Ran,
            prepare: Some((prepared.exit, prepared.tables)),
            load: entry,
            dashboard,
        },
    }
}

fn report_path<P: CollectPlatform>(chosen: Option<&Path>, platform: &P) -> Option<PathBuf> {
    chosen.map_or_else(
        || platform.home().as_deref().map(default_report_path),
        |path| Some(path.to_path_buf()),
    )
}

fn kst_now(notion: &Context) -> Option<String> {
    notion.clock.read().ok().and_then(kst_instant)
}

pub(crate) fn sync<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &SyncOptions,
    (env, platform): (&E, &P),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    let notion = match context(env, platform, options.config.as_deref(), err) {
        Ok(notion) => notion,
        Err(exit) => return exit,
    };
    match keys_ready(&EnvSecretStore::from_env(env)) {
        SecretPresence::Present => {}
        SecretPresence::Absent => {
            write_line(err, &missing_keys_message());
            return CollectExit::TossKeysMissing;
        }
    }
    let path = report_path(options.report.as_deref(), platform);
    let discarded = discard_previous(path.as_deref(), err);
    let started = kst_now(&notion);
    let mut log = Recorded::new(err);
    let mut written = vec![heading(out, "토스 수집 결과")];
    let toss = toss_stage(
        &TossOptions {
            out_dir: options.toss_dir.clone(),
            app_stopped: options.app_stopped,
        },
        (env, platform),
        (out, &mut log),
        Screen::Fetch,
    );
    written.push(heading(out, "공시·뉴스·거시 수집 결과"));
    let stages = match &toss.checked {
        Some(checked) => checked_stages(
            options,
            (env, platform),
            (&notion, checked),
            (out, &mut log),
        ),
        None => skip_unchecked(out, &mut log),
    };
    let [feeds, prepared, load] = stages.exits;
    let exit = verdict(&[toss.exit, feeds, prepared, load], &written);
    let reasons = log.lines();
    let report = SyncReport::assemble(
        SyncParts {
            target: options.target,
            times: (started, kst_now(&notion)),
            exit,
            toss: (toss.exit, toss.entries),
            feeds: stages.feeds,
            notion: stages.notion,
            failure_reasons: reasons,
        },
        toss.checked.as_ref().map(|checked| &checked.guard),
    );
    deliver(path.as_deref(), &report, discarded, err);
    exit
}

pub(crate) fn report<P: CollectPlatform, Out: Write, Err: Write>(
    options: &ReportOptions,
    platform: &P,
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    show_report(
        report_path(options.report.as_deref(), platform).as_deref(),
        out,
        err,
    )
}
