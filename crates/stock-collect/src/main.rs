use std::ffi::OsString;
use std::io;
use std::process::ExitCode;

use application::SecretValue;
use stock_collect::cli::CliArgument;
use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};

struct ProcessEnv;

impl EnvSource for ProcessEnv {
    fn read(&self, variable: CollectEnvVar) -> EnvReading {
        let value = match variable {
            CollectEnvVar::TossClientId => std::env::var("STOCK_COLLECT_TOSS_CLIENT_ID"),
            CollectEnvVar::TossClientSecret => std::env::var("STOCK_COLLECT_TOSS_CLIENT_SECRET"),
            CollectEnvVar::DartApiKey => std::env::var("STOCK_COLLECT_DART_API_KEY"),
            CollectEnvVar::FredApiKey => std::env::var("STOCK_COLLECT_FRED_API_KEY"),
            CollectEnvVar::NotionToken => std::env::var("STOCK_COLLECT_NOTION_TOKEN"),
        };
        value.map_or(EnvReading::Unset, |text| {
            EnvReading::Set(SecretValue::new(text.into_bytes()))
        })
    }
}

fn main() -> ExitCode {
    let arguments: Vec<CliArgument> = std::env::args_os()
        .skip(1)
        .map(|value: OsString| CliArgument::new(value))
        .collect();
    let exit = stock_collect::run(
        &arguments,
        &ProcessEnv,
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    );
    ExitCode::from(exit)
}
