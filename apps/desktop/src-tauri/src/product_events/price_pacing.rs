use std::sync::{Arc, RwLock, RwLockWriteGuard};
use std::time::Duration;

use application::Clock;
use domain::Timestamp;

pub const PRICE_TICK_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickAdmission {
    Now,
    After(Duration),
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trailing {
    Idle,
    Scheduled,
}

struct PacingState {
    last: Option<Timestamp>,
    trailing: Trailing,
}

pub struct PriceTickPacing {
    clock: Arc<dyn Clock>,
    interval: Duration,
    state: RwLock<PacingState>,
}

impl std::fmt::Debug for PriceTickPacing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PriceTickPacing")
    }
}

fn span_of(last: Timestamp, now: Timestamp) -> Option<Duration> {
    let (seconds, nanos) = last.elapsed_until(now).ok()?.as_parts();
    Some(Duration::new(*seconds.as_u64(), *nanos.as_u32()))
}

impl PriceTickPacing {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>, interval: Duration) -> Self {
        Self {
            clock,
            interval,
            state: RwLock::new(PacingState {
                last: None,
                trailing: Trailing::Idle,
            }),
        }
    }

    fn state(&self) -> RwLockWriteGuard<'_, PacingState> {
        match self.state.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn admit(&self) -> TickAdmission {
        let now = self.clock.now();
        let mut state = self.state();
        let waited = state.last.and_then(|last| span_of(last, now));
        match waited {
            Some(span) if span < self.interval => match state.trailing {
                Trailing::Idle => {
                    state.trailing = Trailing::Scheduled;
                    TickAdmission::After(self.interval.saturating_sub(span))
                }
                Trailing::Scheduled => TickAdmission::Skip,
            },
            Some(_) | None => {
                state.last = Some(now);
                TickAdmission::Now
            }
        }
    }

    pub fn fire(&self) {
        let now = self.clock.now();
        let mut state = self.state();
        state.last = Some(now);
        state.trailing = Trailing::Idle;
    }
}

#[cfg(test)]
mod tests;
