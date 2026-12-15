use std::future::{Future, pending, poll_fn};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::task::Poll;
use std::time::Duration;

use sources::SourceWait;

const BASE_SECONDS: u64 = 60;
const PER_REQUEST_SECONDS: u64 = 5;
const NANOS_PER_SECOND: u64 = 1_000_000_000;
const OPEN: u8 = 0;
const CUT: u8 = 1;

pub(crate) struct Allowance {
    inner: Arc<dyn SourceWait>,
    limit: AtomicU64,
    spent: AtomicU64,
    gate: AtomicU8,
}

impl Allowance {
    pub(crate) fn new(inner: Arc<dyn SourceWait>) -> Self {
        Self {
            inner,
            limit: AtomicU64::new(u64::MAX),
            spent: AtomicU64::new(0),
            gate: AtomicU8::new(OPEN),
        }
    }

    pub(crate) fn start(&self, requests: usize) {
        let count = u64::try_from(requests).ok().unwrap_or(u64::MAX);
        let seconds = BASE_SECONDS.saturating_add(PER_REQUEST_SECONDS.saturating_mul(count));
        self.limit
            .store(seconds.saturating_mul(NANOS_PER_SECOND), Ordering::SeqCst);
        self.spent.store(0, Ordering::SeqCst);
        self.gate.store(OPEN, Ordering::SeqCst);
    }

    pub(crate) async fn within<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let mut pinned = pin!(work);
        poll_fn(|context| match pinned.as_mut().poll(context) {
            Poll::Ready(value) => Poll::Ready(Some(value)),
            Poll::Pending => match self.gate.load(Ordering::SeqCst) {
                CUT => Poll::Ready(None),
                _ => Poll::Pending,
            },
        })
        .await
    }
}

impl SourceWait for Allowance {
    fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let asked = u64::try_from(duration.as_nanos()).ok().unwrap_or(u64::MAX);
        let total = self.spent.load(Ordering::SeqCst).saturating_add(asked);
        if total > self.limit.load(Ordering::SeqCst) {
            self.gate.store(CUT, Ordering::SeqCst);
            return Box::pin(pending());
        }
        self.spent.store(total, Ordering::SeqCst);
        self.inner.wait(duration)
    }
}
