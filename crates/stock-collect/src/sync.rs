use std::io::Write;
use std::path::PathBuf;

use crate::cli::{FeedsOptions, SyncOptions, TossOptions};
use crate::dashboard::DashboardPlan;
use crate::env::EnvSource;
use crate::exit::CollectExit;
use crate::feeds::feeds_stage;
use crate::notion::{
    CollectPlatform, Context, Mistypes, Readiness, Standing, context, load_folders, prepare,
    standing,
};
use crate::secret_store::{EnvSecretStore, SecretPresence};
use crate::toss::{Checked, Screen, keys_ready, missing_keys_message, toss_stage};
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

fn skip_unchecked<Out: Write, Err: Write>(out: &mut Out, err: &mut Err) -> [CollectExit; 3] {
    let shown = match writeln!(out, "공시·뉴스·거시: 계좌번호 검사 불가로 건너뜀")
    {
        Ok(()) => CollectExit::LoadPartiallyFailed,
        Err(_) => CollectExit::OutputFailed,
    };
    write_line(
        err,
        "토스 계좌번호를 확인하지 못해 공시·뉴스·거시를 받지 않았고 노션에 아무것도 보내지 않았습니다. 이미 노션에 있는 행은 그대로 둡니다.",
    );
    [
        shown,
        CollectExit::LoadPartiallyFailed,
        CollectExit::LoadPartiallyFailed,
    ]
}

fn checked_stages<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &SyncOptions,
    (env, platform): (&E, &P),
    (notion, checked): (&Context, &Checked),
    (out, err): (&mut Out, &mut Err),
) -> [CollectExit; 3] {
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
    let load = match prepared.readiness {
        Readiness::Loadable => {
            let plan = DashboardPlan {
                prepared: prepared.dashboard,
                accounts: &checked.accounts,
            };
            load_folders(
                notion,
                options.target,
                (&folders, Some(&checked.guard), Some(&plan)),
                out,
                err,
            )
        }
        Readiness::Unloadable => prepared.exit,
    };
    [feeds.exit, prepared.exit, load]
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
    let mut written = vec![heading(out, "토스 수집 결과")];
    let toss = toss_stage(
        &TossOptions {
            out_dir: options.toss_dir.clone(),
            app_stopped: options.app_stopped,
        },
        (env, platform),
        (out, err),
        Screen::Fetch,
    );
    written.push(heading(out, "공시·뉴스·거시 수집 결과"));
    let [feeds, prepared, load] = match &toss.checked {
        Some(checked) => checked_stages(options, (env, platform), (&notion, checked), (out, err)),
        None => skip_unchecked(out, err),
    };
    verdict(&[toss.exit, feeds, prepared, load], &written)
}
