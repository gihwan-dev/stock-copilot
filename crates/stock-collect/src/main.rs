use std::ffi::OsString;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use application::{Clock, SecretValue};
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use notion_sink::{NotionEndpoint, PaceClock};
use stock_collect::cli::CliArgument;
use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
use stock_collect::notion::{CollectPlatform, NotionRuntime};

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

#[derive(Debug, Clone, Copy)]
struct SystemClock {
    fallback: Timestamp,
}

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| {
                let seconds = i64::try_from(since.as_secs()).ok()?;
                Timestamp::from_parts(
                    UnixSeconds::new(seconds),
                    Nanosecond::new(since.subsec_nanos()),
                    OffsetSeconds::new(0),
                )
                .ok()
            })
            .unwrap_or(self.fallback)
    }
}

#[derive(Debug, Clone, Copy)]
struct TokioPace {
    start: Instant,
}

impl PaceClock for TokioPace {
    fn since_start(&self) -> Duration {
        Instant::now().saturating_duration_since(self.start)
    }

    fn sleep(&self, span: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(span))
    }
}

struct ProcessPlatform;

impl CollectPlatform for ProcessPlatform {
    fn notion_runtime(&self) -> Option<NotionRuntime> {
        let fallback = Timestamp::from_parts(
            UnixSeconds::new(0),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .ok()?;
        Some(NotionRuntime {
            home: std::env::home_dir(),
            clock: Arc::new(SystemClock { fallback }),
            pace: Arc::new(TokioPace {
                start: Instant::now(),
            }),
            endpoint: NotionEndpoint::public_api().ok()?,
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
