use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use notion_sink::PaceClock;

use crate::notion::{ClockUnavailable, WallClock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemClock;

impl WallClock for SystemClock {
    fn read(&self) -> Result<Timestamp, ClockUnavailable> {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_error| ClockUnavailable)?;
        let seconds = i64::try_from(since.as_secs()).map_err(|_error| ClockUnavailable)?;
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(since.subsec_nanos()),
            OffsetSeconds::new(0),
        )
        .map_err(|_error| ClockUnavailable)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TokioPace {
    start: Instant,
}

impl TokioPace {
    #[must_use]
    pub fn started() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl PaceClock for TokioPace {
    fn since_start(&self) -> Duration {
        Instant::now().saturating_duration_since(self.start)
    }

    fn sleep(&self, span: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(span))
    }
}
