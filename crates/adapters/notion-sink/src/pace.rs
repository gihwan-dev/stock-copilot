use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;

pub const REQUEST_INTERVAL: Duration = Duration::from_millis(334);

pub trait PaceClock: Send + Sync {
    fn since_start(&self) -> Duration;
    fn sleep(&self, span: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

pub struct RequestPacer {
    clock: Arc<dyn PaceClock>,
    next_slot: Mutex<Option<Duration>>,
}

impl std::fmt::Debug for RequestPacer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RequestPacer")
    }
}

impl RequestPacer {
    #[must_use]
    pub fn new(clock: Arc<dyn PaceClock>) -> Self {
        Self {
            clock,
            next_slot: Mutex::new(None),
        }
    }

    pub async fn acquire(&self) {
        let mut slot = self.next_slot.lock().await;
        let current = self.clock.since_start();
        let start = match *slot {
            Some(next) if next > current => {
                self.clock.sleep(next.saturating_sub(current)).await;
                next
            }
            Some(_) | None => current,
        };
        *slot = Some(start.saturating_add(REQUEST_INTERVAL));
    }

    pub async fn pause(&self, span: Duration) {
        self.clock.sleep(span).await;
    }
}
