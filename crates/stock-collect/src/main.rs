use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use application::SecretValue;
use broker_toss::{TokioRequestWait, TossEndpoint};
use notion_sink::NotionEndpoint;
use sources::{SourceEndpoint, TokioSourceWait};
use stock_collect::cli::CliArgument;
use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
use stock_collect::feeds::FeedsRuntime;
use stock_collect::notion::{CollectPlatform, NotionRuntime};
use stock_collect::system_clock::{SystemClock, TokioPace};
use stock_collect::toss::TossRuntime;
use stock_collect::toss_lock::default_lock_path;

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

struct ProcessPlatform;

impl CollectPlatform for ProcessPlatform {
    fn notion_runtime(&self) -> Option<NotionRuntime> {
        Some(NotionRuntime {
            home: std::env::home_dir(),
            clock: Arc::new(SystemClock),
            pace: Arc::new(TokioPace::started()),
            endpoint: NotionEndpoint::public_api().ok()?,
        })
    }

    fn view_log(&self) -> Option<PathBuf> {
        std::env::var("STOCK_COLLECT_DEBUG_VIEWS")
            .ok()
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
    }

    fn home(&self) -> Option<PathBuf> {
        std::env::home_dir()
    }

    fn toss_runtime(&self) -> Option<TossRuntime> {
        let home = std::env::home_dir();
        Some(TossRuntime {
            lock_path: home.as_deref().map(default_lock_path),
            home,
            clock: Arc::new(SystemClock),
            wait: Arc::new(TokioRequestWait),
            endpoint: TossEndpoint::production(),
        })
    }

    fn feeds_runtime(&self) -> Option<FeedsRuntime> {
        Some(FeedsRuntime {
            home: std::env::home_dir(),
            clock: Arc::new(SystemClock),
            wait: Arc::new(TokioSourceWait),
            endpoint: SourceEndpoint::live(),
        })
    }
}

fn main() -> ExitCode {
    let arguments: Vec<CliArgument> = std::env::args_os()
        .skip(1)
        .map(|value: OsString| CliArgument::new(value))
        .collect();
    let exit = stock_collect::run_with(
        &arguments,
        (&ProcessEnv, &ProcessPlatform),
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    );
    ExitCode::from(exit)
}
