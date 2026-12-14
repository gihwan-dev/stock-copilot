mod check_env;
pub mod cli;
pub mod env;
pub mod exit;
pub mod secret_store;

use std::io::Write;

use crate::cli::{CliArgument, Command, Usage, parse_args};
use crate::env::EnvSource;
use crate::exit::CollectExit;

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
        Err(error) => {
            write_line(err, &error.to_string());
            CollectExit::UsageError
        }
    }
}
