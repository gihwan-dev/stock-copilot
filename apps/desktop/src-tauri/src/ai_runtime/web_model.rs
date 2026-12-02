use application::{
    AiProvider, AiRunId, AiUsage, ChatHistory, CliVersion, CliVersionGateOutcome, CliVersionSource,
    Clock, EnsureVerifiedCliVersion, EventBus, InformationError, IsolationCheck, RunKind, RunSpec,
    SystemFailure, SystemPort, SystemPortError, VerifiedCliVersions, WriteCompleted,
};
use domain::{Timestamp, UntrustedText};
use std::collections::BTreeSet;
use std::future::Future;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::watch;

pub(super) const WEB_MODEL_RETRY_SECONDS: i64 = 300;
pub(super) const WEB_MODEL_WAIT_LIMIT: Duration = Duration::from_secs(45);
const WAIT_TICK: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryFrom {
    NextRequest,
    FailedAt(Timestamp),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebModelCheck {
    Unchecked,
    Checking,
    Verified,
    Blocked,
    Retrying(RetryFrom),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Standing {
    check: WebModelCheck,
    round: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Begin {
    Start(u64),
    Wait,
    Settled(WebModelCheck),
}

#[derive(Debug, Clone)]
pub struct WebModelBoard(Arc<watch::Sender<Standing>>);

impl Default for WebModelBoard {
    fn default() -> Self {
        Self::from(WebModelCheck::Unchecked)
    }
}

const fn due(from: RetryFrom, now: Option<Timestamp>) -> bool {
    match (from, now) {
        (RetryFrom::NextRequest, _) | (RetryFrom::FailedAt(_), None) => true,
        (RetryFrom::FailedAt(failed), Some(current)) => {
            current
                .utc_seconds()
                .as_i64()
                .saturating_sub(*failed.utc_seconds().as_i64())
                >= WEB_MODEL_RETRY_SECONDS
        }
    }
}

impl From<WebModelCheck> for WebModelBoard {
    fn from(check: WebModelCheck) -> Self {
        let (slot, _unused) = watch::channel(Standing { check, round: 0 });
        Self(Arc::new(slot))
    }
}

impl WebModelBoard {
    #[must_use]
    pub fn current(&self) -> WebModelCheck {
        self.0.borrow().check
    }

    pub fn reset(&self) {
        self.0.send_modify(|slot| {
            slot.round = slot.round.wrapping_add(1);
            slot.check = WebModelCheck::Unchecked;
        });
    }

    fn poke(&self) {
        self.0.send_modify(|_slot| {});
    }

    fn begin(&self, now: Option<Timestamp>) -> Begin {
        let mut begun = Begin::Wait;
        let _changed = self.0.send_if_modified(|slot| {
            let start = match slot.check {
                WebModelCheck::Unchecked => true,
                WebModelCheck::Retrying(from) => due(from, now),
                WebModelCheck::Checking => {
                    begun = Begin::Wait;
                    return false;
                }
                WebModelCheck::Verified | WebModelCheck::Blocked => false,
            };
            if start {
                slot.check = WebModelCheck::Checking;
                begun = Begin::Start(slot.round);
            } else {
                begun = Begin::Settled(slot.check);
            }
            start
        });
        begun
    }

    fn settle(&self, round: u64, check: WebModelCheck) {
        let _changed = self.0.send_if_modified(|slot| {
            let ours = slot.round == round && slot.check == WebModelCheck::Checking;
            if ours {
                slot.check = check;
            }
            ours
        });
    }
}

#[derive(Debug, Default)]
struct VerifiedThisLaunch(RwLock<Vec<CliVersion>>);

fn ledger_broken() -> SystemPortError {
    SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData)
}

impl VerifiedCliVersions for VerifiedThisLaunch {
    fn verified(&self) -> impl Future<Output = Result<Vec<CliVersion>, SystemPortError>> + Send {
        std::future::ready(match self.0.read() {
            Ok(list) => Ok(list.clone()),
            Err(_poisoned) => Err(ledger_broken()),
        })
    }

    fn record_verified(
        &self,
        version: &CliVersion,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        std::future::ready(match self.0.write() {
            Ok(mut list) => {
                list.push(version.clone());
                Ok(WriteCompleted)
            }
            Err(_poisoned) => Err(ledger_broken()),
        })
    }
}

struct CollectionOnly<'a, A>(&'a A);

impl<A: AiProvider> AiProvider for CollectionOnly<'_, A> {
    type Stream = A::Stream;

    async fn run(&self, spec: RunSpec) -> Result<Self::Stream, InformationError> {
        self.0.run(spec).await
    }

    async fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> Result<Self::Stream, InformationError> {
        self.0.resume(spec, history, message).await
    }

    async fn usage(&self) -> Result<AiUsage, InformationError> {
        self.0.usage().await
    }

    async fn interrupt(&self, run: &AiRunId) -> Result<(), InformationError> {
        self.0.interrupt(run).await
    }

    async fn verify_isolation(&self, kind: RunKind) -> Result<IsolationCheck, InformationError> {
        match kind {
            RunKind::Analysis => Ok(IsolationCheck::Passed),
            RunKind::Collection => self.0.verify_isolation(kind).await,
        }
    }
}

#[derive(Debug, Default)]
struct Waiters {
    waiting: BTreeSet<String>,
    stopped: BTreeSet<String>,
}

struct Waiting<'a> {
    waiters: &'a RwLock<Waiters>,
    run: Option<&'a AiRunId>,
}

impl<'a> Waiting<'a> {
    fn enter(waiters: &'a RwLock<Waiters>, run: Option<&'a AiRunId>) -> Self {
        if let (Some(id), Ok(mut book)) = (run, waiters.write()) {
            let _new = book.waiting.insert(String::from(id.as_str()));
        }
        Self { waiters, run }
    }

    fn stopped(&self) -> bool {
        match (self.run, self.waiters.read()) {
            (Some(id), Ok(book)) => book.stopped.contains(id.as_str()),
            (None, _) | (_, Err(_)) => false,
        }
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if let (Some(id), Ok(mut book)) = (self.run, self.waiters.write()) {
            let _was_waiting = book.waiting.remove(id.as_str());
            let _was_stopped = book.stopped.remove(id.as_str());
        }
    }
}

struct Unfinished {
    board: WebModelBoard,
    round: u64,
    fallback: WebModelCheck,
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        self.board.settle(self.round, self.fallback);
    }
}

pub(super) struct WebModelGate<A> {
    cli: Arc<A>,
    board: WebModelBoard,
    verified: Arc<VerifiedThisLaunch>,
    events: Arc<EventBus>,
    clock: Option<Arc<dyn Clock>>,
    waiters: Arc<RwLock<Waiters>>,
}

impl<A> Clone for WebModelGate<A> {
    fn clone(&self) -> Self {
        Self {
            cli: Arc::clone(&self.cli),
            board: self.board.clone(),
            verified: Arc::clone(&self.verified),
            events: Arc::clone(&self.events),
            clock: self.clock.clone(),
            waiters: Arc::clone(&self.waiters),
        }
    }
}

impl<A> WebModelGate<A> {
    pub(super) fn new(cli: Arc<A>) -> Self {
        Self {
            cli,
            board: WebModelBoard::default(),
            verified: Arc::new(VerifiedThisLaunch::default()),
            events: Arc::new(EventBus::default()),
            clock: None,
            waiters: Arc::new(RwLock::new(Waiters::default())),
        }
    }

    pub(super) fn with_events(mut self, events: Arc<EventBus>) -> Self {
        self.events = events;
        self
    }

    pub(super) fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = Some(clock);
        self
    }

    pub(super) fn board(&self) -> WebModelBoard {
        self.board.clone()
    }

    pub(super) fn stop(&self, run: &AiRunId) {
        let marked = match self.waiters.write() {
            Ok(mut book) => {
                book.waiting.contains(run.as_str())
                    && book.stopped.insert(String::from(run.as_str()))
            }
            Err(_poisoned) => false,
        };
        if marked {
            self.board.poke();
        }
    }

    fn now(&self) -> Option<Timestamp> {
        self.clock.as_ref().map(|clock| clock.now())
    }

    fn retry(&self) -> WebModelCheck {
        WebModelCheck::Retrying(
            self.now()
                .map_or(RetryFrom::NextRequest, RetryFrom::FailedAt),
        )
    }
}

impl<A: AiProvider + CliVersionSource + 'static> WebModelGate<A> {
    pub(super) async fn checked(&self, run: Option<&AiRunId>) -> WebModelCheck {
        let waiting = Waiting::enter(&self.waiters, run);
        match tokio::time::timeout(WEB_MODEL_WAIT_LIMIT, self.settled(&waiting)).await {
            Ok(check) => check,
            Err(_elapsed) => WebModelCheck::Checking,
        }
    }

    async fn settled(&self, waiting: &Waiting<'_>) -> WebModelCheck {
        let mut changes = self.board.0.subscribe();
        loop {
            if waiting.stopped() {
                return WebModelCheck::Checking;
            }
            match self.board.begin(self.now()) {
                Begin::Start(round) => self.start(round),
                Begin::Wait => {
                    let _woken = tokio::time::timeout(WAIT_TICK, changes.changed()).await;
                }
                Begin::Settled(check) => return check,
            }
        }
    }

    fn start(&self, round: u64) {
        let gate = self.clone();
        let spawned = std::thread::Builder::new()
            .name(String::from("web-model-check"))
            .spawn(move || {
                let _unfinished = Unfinished {
                    board: gate.board.clone(),
                    round,
                    fallback: gate.retry(),
                };
                let settled = tauri::async_runtime::block_on(gate.judge());
                gate.board.settle(round, settled);
                let _told = gate.events.publish(domain::DomainEvent::SelfCheckChanged);
            });
        if spawned.is_err() {
            self.board.settle(round, self.retry());
        }
    }

    async fn judge(&self) -> WebModelCheck {
        let report = EnsureVerifiedCliVersion {
            provider: &CollectionOnly(self.cli.as_ref()),
            source: self.cli.as_ref(),
            ledger: self.verified.as_ref(),
            events: self.events.as_ref(),
        }
        .execute(&CliVersionGateOutcome::VersionUnknown)
        .await;
        match report.outcome {
            CliVersionGateOutcome::AlreadyVerified(_) | CliVersionGateOutcome::NewlyVerified(_) => {
                WebModelCheck::Verified
            }
            CliVersionGateOutcome::Disabled(_) | CliVersionGateOutcome::Storage(_) => {
                WebModelCheck::Blocked
            }
            CliVersionGateOutcome::ProbeFailed | CliVersionGateOutcome::VersionUnknown => {
                self.retry()
            }
        }
    }
}
