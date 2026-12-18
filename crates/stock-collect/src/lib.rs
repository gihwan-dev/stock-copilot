pub mod account_guard;
mod check_env;
pub mod cli;
pub mod config;
mod dashboard;
pub mod env;
pub mod exit;
pub mod feeds;
mod feeds_anchor;
mod feeds_budget;
mod feeds_progress;
mod feeds_records;
mod feeds_sources;
mod feeds_store;
pub mod notion;
pub mod records;
pub mod secret_store;
mod sync;
mod sync_report;
pub mod system_clock;
pub mod toss;
pub mod toss_lock;
mod toss_records;
mod toss_store;
mod toss_summary;
mod toss_support;
pub mod validate;

use std::io::Write;

use crate::cli::{CliArgument, Command, Usage, parse_args};
use crate::env::EnvSource;
use crate::exit::CollectExit;
use crate::notion::{CollectPlatform, OfflinePlatform};

fn write_line<W: Write>(writer: &mut W, text: &str) {
    match writeln!(writer, "{text}") {
        Ok(()) | Err(_) => {}
    }
}

pub fn run<E: EnvSource, Out: Write, Err: Write>(
    arguments: &[CliArgument],
    env: &E,
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    run_with(arguments, (env, &OfflinePlatform), out, err)
}

pub fn run_with<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    arguments: &[CliArgument],
    (env, platform): (&E, &P),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    match parse_args(arguments) {
        Ok(Command::Usage) => {
            if writeln!(out, "{Usage}").is_ok() {
                CollectExit::Success
            } else {
                write_line(err, "표준 출력에 사용법을 기록하지 못했습니다.");
                CollectExit::OutputFailed
            }
        }
        Ok(Command::CheckEnv) => check_env::check_env(env, out, err),
        Ok(Command::NotionInit(options)) => {
            notion::notion_init(&options, (env, platform), out, err)
        }
        Ok(Command::NotionLoad(options)) => {
            notion::notion_load(&options, (env, platform), out, err)
        }
        Ok(Command::NotionLoadFrom(options)) => {
            notion::notion_load_from(&options, (env, platform), out, err)
        }
        Ok(Command::Sync(options)) => sync::sync(&options, (env, platform), out, err),
        Ok(Command::Report(options)) => sync::report(&options, platform, out, err),
        Ok(Command::Toss(options)) => toss::toss_collect(&options, (env, platform), out, err),
        Ok(Command::Feeds(options)) => feeds::feeds_collect(&options, (env, platform), out, err),
        Err(error) => {
            write_line(err, &error.to_string());
            CollectExit::UsageError
        }
    }
}
