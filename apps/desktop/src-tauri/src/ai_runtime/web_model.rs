use application::{
    AiProvider, AiRunId, AiUsage, ChatHistory, CliVersion, CliVersionGateOutcome, CliVersionSource,
    EnsureVerifiedCliVersion, EventBus, InformationError, IsolationCheck, IsolationFailure,
    RunKind, RunSpec, SystemFailure, SystemPort, SystemPortError, VerifiedCliVersions,
    WriteCompleted, isolation_check_observation,
};
use domain::UntrustedText;
use std::collections::BTreeSet;
use std::future::Future;
use std::sync::{Arc, RwLock, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::watch;

pub(super) const WEB_MODEL_RETRY_DELAY: Duration = Duration::from_secs(300);
pub(super) const WEB_MODEL_WAIT_MARGIN: Duration = Duration::from_secs(4);
pub(super) const WEB_MODEL_WAIT_LIMIT: Duration =
    crate::antigravity::CHECK_LIMIT.saturating_add(WEB_MODEL_WAIT_MARGIN);
const WAIT_TICK: Duration = Duration::from_millis(200);
const EXIT_JOIN_STEP: Duration = Duration::from_millis(10);
const EXIT_JOIN_STEPS: u32 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryWhen {
    Later,
    NextRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebModelCheck {
    Unchecked,
    Checking,
    Verified,
    Blocked,
    NeedsKey,
    Retrying(RetryWhen),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GateAnswer {
    Known(WebModelCheck),
    Superseded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Worker {
    Idle,
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Door {
    Open,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Standing {
    check: WebModelCheck,
    round: u64,
    worker: Worker,
    door: Door,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Begin {
    Start(u64),
    Wait,
    Settled(WebModelCheck),
    Superseded,
}

impl Standing {
    const fn next(&self, round: u64) -> Begin {
        match self.door {
            Door::Closed => Begin::Settled(WebModelCheck::Unchecked),
            Door::Open if self.round != round => Begin::Superseded,
            Door::Open => self.next_in_round(round),
        }
    }

    const fn next_in_round(&self, round: u64) -> Begin {
        match (self.check, self.worker) {
            (
                WebModelCheck::Unchecked | WebModelCheck::Retrying(RetryWhen::NextRequest),
                Worker::Idle,
            ) => Begin::Start(round),
            (
                WebModelCheck::Unchecked | WebModelCheck::Retrying(RetryWhen::NextRequest),
                Worker::Busy,
            )
            | (WebModelCheck::Checking, _) => Begin::Wait,
            (
                WebModelCheck::Verified
                | WebModelCheck::Blocked
                | WebModelCheck::NeedsKey
                | WebModelCheck::Retrying(RetryWhen::Later),
                _,
            ) => Begin::Settled(self.check),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WebModelBoard(Arc<watch::Sender<Standing>>);

impl Default for WebModelBoard {
    fn default() -> Self {
        Self::from(WebModelCheck::Unchecked)
    }
}

impl From<WebModelCheck> for WebModelBoard {
    fn from(check: WebModelCheck) -> Self {
        let (standing, _unused) = watch::channel(Standing {
            check,
            round: 0,
            worker: Worker::Idle,
            door: Door::Open,
        });
        Self(Arc::new(standing))
    }
}

impl WebModelBoard {
    #[must_use]
    pub fn current(&self) -> WebModelCheck {
        self.0.borrow().check
    }

    pub fn reset(&self) {
        self.0.send_modify(|standing| {
            standing.round = standing.round.wrapping_add(1);
            standing.check = WebModelCheck::Unchecked;
        });
    }

    fn turn(&self) -> u64 {
        self.0.borrow().round
    }

    fn poke(&self) {
        self.0.send_modify(|_standing| {});
    }

    fn close(&self) {
        self.0.send_modify(|standing| standing.door = Door::Closed);
    }

    fn begin(&self, round: u64) -> Begin {
        let mut begun = Begin::Wait;
        let _changed = self.0.send_if_modified(|standing| {
            begun = standing.next(round);
            match begun {
                Begin::Start(_) => {
                    standing.check = WebModelCheck::Checking;
                    standing.worker = Worker::Busy;
                    true
                }
                Begin::Wait | Begin::Settled(_) | Begin::Superseded => false,
            }
        });
        begun
    }

    fn finish(&self, round: u64, verdict: WebModelCheck) {
        self.0.send_modify(|standing| {
            standing.worker = Worker::Idle;
            if standing.round == round && standing.check == WebModelCheck::Checking {
                standing.check = verdict;
            }
        });
    }

    fn ripen(&self, round: u64) {
        let _changed = self.0.send_if_modified(|standing| {
            let ours = standing.round == round
                && standing.check == WebModelCheck::Retrying(RetryWhen::Later);
            if ours {
                standing.check = WebModelCheck::Retrying(RetryWhen::NextRequest);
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
    verdict: WebModelCheck,
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        self.board.finish(self.round, self.verdict);
    }
}

pub(super) struct WebModelGate<A> {
    cli: Arc<A>,
    board: WebModelBoard,
    verified: Arc<VerifiedThisLaunch>,
    events: Arc<EventBus>,
    retry_delay: Duration,
    waiters: Arc<RwLock<Waiters>>,
    worker: Arc<RwLock<Option<JoinHandle<()>>>>,
}

impl<A> Clone for WebModelGate<A> {
    fn clone(&self) -> Self {
        Self {
            cli: Arc::clone(&self.cli),
            board: self.board.clone(),
            verified: Arc::clone(&self.verified),
            events: Arc::clone(&self.events),
            retry_delay: self.retry_delay,
            waiters: Arc::clone(&self.waiters),
            worker: Arc::clone(&self.worker),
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
            retry_delay: WEB_MODEL_RETRY_DELAY,
            waiters: Arc::new(RwLock::new(Waiters::default())),
            worker: Arc::new(RwLock::new(None)),
        }
    }

    pub(super) fn with_events(mut self, events: Arc<EventBus>) -> Self {
        self.events = events;
        self
    }

    pub(super) const fn with_retry_delay(mut self, delay: Duration) -> Self {
        self.retry_delay = delay;
        self
    }

    pub(super) fn board(&self) -> WebModelBoard {
        self.board.clone()
    }

    pub(super) fn turn(&self) -> u64 {
        self.board.turn()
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

    pub(super) fn close(&self) {
        self.board.close();
    }

    pub(super) fn join(&self) {
        let Some(handle) = self.worker.write().ok().and_then(|mut slot| slot.take()) else {
            return;
        };
        let (_keep, pause) = mpsc::channel::<()>();
        for _step in 0..EXIT_JOIN_STEPS {
            if handle.is_finished() {
                break;
            }
            match pause.recv_timeout(EXIT_JOIN_STEP) {
                Ok(()) | Err(_) => {}
            }
        }
        if handle.is_finished() {
            match handle.join() {
                Ok(()) | Err(_) => {}
            }
        }
    }

    fn retry_later(&self, round: u64) {
        let (board, delay) = (self.board.clone(), self.retry_delay);
        let _timer = tauri::async_runtime::spawn(async move {
            tokio::time::sleep(delay).await;
            board.ripen(round);
        });
    }
}

impl<A: AiProvider + CliVersionSource + 'static> WebModelGate<A> {
    pub(super) async fn checked(&self, run: Option<&AiRunId>, round: u64) -> GateAnswer {
        let waiting = Waiting::enter(&self.waiters, run);
        match tokio::time::timeout(WEB_MODEL_WAIT_LIMIT, self.settled(&waiting, round)).await {
            Ok(answer) => answer,
            Err(_elapsed) => GateAnswer::Known(WebModelCheck::Checking),
        }
    }

    async fn settled(&self, waiting: &Waiting<'_>, round: u64) -> GateAnswer {
        let mut changes = self.board.0.subscribe();
        loop {
            if waiting.stopped() {
                return GateAnswer::Known(WebModelCheck::Checking);
            }
            match self.board.begin(round) {
                Begin::Start(started) => self.start(started),
                Begin::Wait => {
                    let _woken = tokio::time::timeout(WAIT_TICK, changes.changed()).await;
                }
                Begin::Settled(check) => return GateAnswer::Known(check),
                Begin::Superseded => return GateAnswer::Superseded,
            }
        }
    }

    fn start(&self, round: u64) {
        let gate = self.clone();
        let spawned = std::thread::Builder::new()
            .name(String::from("web-model-check"))
            .spawn(move || gate.work(round));
        match (spawned, self.worker.write()) {
            (Ok(handle), Ok(mut slot)) => {
                let _previous = slot.replace(handle);
            }
            (Ok(_detached), Err(_poisoned)) => {}
            (Err(_error), _) => self
                .board
                .finish(round, WebModelCheck::Retrying(RetryWhen::NextRequest)),
        }
    }

    fn work(&self, round: u64) {
        let verdict = {
            let mut unfinished = Unfinished {
                board: self.board.clone(),
                round,
                verdict: WebModelCheck::Retrying(RetryWhen::NextRequest),
            };
            unfinished.verdict = tauri::async_runtime::block_on(self.judge());
            unfinished.verdict
        };
        if verdict == WebModelCheck::Retrying(RetryWhen::Later) {
            self.retry_later(round);
        }
        let _told = self.events.publish(domain::DomainEvent::SelfCheckChanged);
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
            CliVersionGateOutcome::Disabled(cause)
                if cause == isolation_check_observation(IsolationFailure::ApiKeySource) =>
            {
                WebModelCheck::NeedsKey
            }
            CliVersionGateOutcome::Disabled(_) | CliVersionGateOutcome::Storage(_) => {
                WebModelCheck::Blocked
            }
            CliVersionGateOutcome::ProbeFailed | CliVersionGateOutcome::VersionUnknown => {
                WebModelCheck::Retrying(RetryWhen::Later)
            }
        }
    }
}
