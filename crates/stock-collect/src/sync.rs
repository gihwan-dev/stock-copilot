use std::io::Write;
use std::path::PathBuf;

use crate::account_guard::AccountNumbers;
use crate::cli::{FeedsOptions, SyncOptions, TossOptions};
use crate::env::EnvSource;
use crate::exit::CollectExit;
use crate::feeds::feeds_stage;
use crate::notion::{CollectPlatform, context, load_folders, prepare};
use crate::secret_store::{EnvSecretStore, SecretPresence};
use crate::toss::{Screen, keys_ready, missing_keys_message, toss_stage};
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
    let output_failed =
        exits.contains(&CollectExit::OutputFailed) || written.contains(&Written::Failed);
    if output_failed {
        CollectExit::OutputFailed
    } else if exits.iter().all(|exit| *exit == CollectExit::Success) {
        CollectExit::Success
    } else {
        CollectExit::LoadPartiallyFailed
    }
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
    let none = AccountNumbers::none();
    let feeds = feeds_stage(
        &FeedsOptions {
            out_dir: options.feeds_dir.clone(),
        },
        (env, platform),
        (out, err),
        toss.guard.as_ref().unwrap_or(&none),
    );
    let load = if let (Some(guard), Some(folder)) = (&toss.guard, &toss.folder) {
        let folders: Vec<PathBuf> = [Some(folder.clone()), feeds.folder.clone()]
            .into_iter()
            .flatten()
            .collect();
        let prepared = prepare(&notion, options.target, out, err);
        if prepared == CollectExit::Success {
            load_folders(&notion, options.target, (&folders, guard), out, err)
        } else {
            prepared
        }
    } else {
        write_line(
            err,
            "토스 계좌번호를 확인하지 못해 노션에 아무것도 보내지 않았습니다. 이미 노션에 있는 행은 그대로 둡니다.",
        );
        CollectExit::LoadPartiallyFailed
    };
    verdict(&[toss.exit, feeds.exit, load], &written)
}
