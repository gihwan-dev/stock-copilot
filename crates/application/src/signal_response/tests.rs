use std::future::Future;
use std::pin::Pin;
use std::sync::RwLock;
use std::task::{Context, Poll, Waker};

use domain::{
    BuySignalOccurrenceId, CalendarDate, CalendarYear, ClientOrderId, DayNumber, HistoricalSignal,
    HistoricalSignalOccurrence, InstrumentId, IssuedEstimateTaskId, MonthNumber, Nanosecond,
    OffsetSeconds, OutcomeHorizon, ProposalId, ResolvedOrderInstrument, RuleScorecardEntry,
    RuleSignalDirection, RuleSignalSnapshotId, RuleSnapshotHead, RuleVersion, SignalResponse,
    SignalResponseKind, Timestamp, UnixSeconds,
};

use super::{
    ExecutionLink, GetRuleSignalScorecard, RecordSignalExecution, RuleScorecardError,
    RuleScorecardView, SignalResponseRepository, SkipOccurrenceError, SkipSignalOccurrence,
};
use crate::{
    Clock, RecordOutcome, RetryDelay, SignalCommitOutcome, SignalMutation, SignalRepository,
    SignalRevision, SignalSkip, SignalSkipRepository, SignalSnapshot, SignalSourceFacts,
    SkipReason, SystemFailure, SystemPort, SystemPortError, WriteCompleted,
};

fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut pinned = Box::pin(future);
    loop {
        match Pin::as_mut(&mut pinned).poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

fn at() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_780_000_000),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn broken() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    )
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        at()
    }
}

fn instrument() -> InstrumentId {
    InstrumentId::try_new("kr:005930").expect("종목")
}

fn snap(id: &str) -> RuleSignalSnapshotId {
    RuleSignalSnapshotId::try_new(id).expect("스냅숏")
}

#[derive(Default)]
struct Store {
    heads: Vec<RuleSnapshotHead>,
    heads_fail: Option<SystemPortError>,
    response_fail: Option<SystemPortError>,
    responses: RwLock<Vec<SignalResponse>>,
    skips: RwLock<Vec<SignalSkip>>,
    entries: Vec<RuleScorecardEntry>,
}

impl SignalResponseRepository for Store {
    fn snapshot_heads(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Vec<RuleSnapshotHead>, SystemPortError>> + Send {
        std::future::ready(self.heads_fail.map_or_else(|| Ok(self.heads.clone()), Err))
    }

    fn record_response(
        &self,
        response: &SignalResponse,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
        if let Some(failure) = self.response_fail {
            return std::future::ready(Err(failure));
        }
        let mut stored = self.responses.write().expect("잠금");
        let outcome = if stored
            .iter()
            .any(|existing| existing.snapshot_id() == response.snapshot_id())
        {
            RecordOutcome::AlreadyRecorded
        } else {
            stored.push(response.clone());
            RecordOutcome::Recorded
        };
        std::future::ready(Ok(outcome))
    }

    fn scorecard_entries(
        &self,
    ) -> impl Future<Output = Result<Vec<RuleScorecardEntry>, SystemPortError>> + Send {
        std::future::ready(
            self.heads_fail
                .map_or_else(|| Ok(self.entries.clone()), Err),
        )
    }
}

impl SignalSkipRepository for Store {
    fn record_skip(
        &self,
        skip: &SignalSkip,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        self.skips.write().expect("잠금").push(skip.clone());
        std::future::ready(Ok(WriteCompleted))
    }
}

impl SignalRepository for Store {
    fn snapshot(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<SignalSnapshot, SystemPortError>> + Send {
        std::future::ready(Ok(SignalSnapshot {
            revision: SignalRevision::new(1),
            submission: None,
            current: None,
        }))
    }

    fn commit(
        &self,
        _instrument: &InstrumentId,
        _expected: &SignalSnapshot,
        _mutation: &SignalMutation,
    ) -> impl Future<Output = Result<SignalCommitOutcome, SystemPortError>> + Send {
        std::future::ready(Err(broken()))
    }

    fn occurrences(
        &self,
        _instrument: &InstrumentId,
        _identity: &ResolvedOrderInstrument,
    ) -> impl Future<Output = Result<Vec<HistoricalSignalOccurrence>, SystemPortError>> + Send {
        std::future::ready(Err(broken()))
    }

    fn sources(
        &self,
        _task: &IssuedEstimateTaskId,
    ) -> impl Future<Output = Result<SignalSourceFacts, SystemPortError>> + Send {
        std::future::ready(Err(broken()))
    }

    fn current(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Vec<HistoricalSignal>, SystemPortError>> + Send {
        std::future::ready(Err(broken()))
    }
}

fn heads() -> Vec<RuleSnapshotHead> {
    vec![RuleSnapshotHead {
        snapshot_id: snap("snap-1"),
        occurrence_id: Some(BuySignalOccurrenceId::try_new("occ-1").expect("발생")),
        direction: RuleSignalDirection::Buy,
    }]
}

#[test]
fn skipping_a_known_snapshot_records_the_response_and_the_plain_skip() {
    let store = Store {
        heads: heads(),
        ..Store::default()
    };
    let reason = SkipReason::try_new("이미 많이 올랐다").expect("사유");
    let skip = block_on(SkipSignalOccurrence::new(&store, &FixedClock).execute(
        instrument(),
        snap("snap-1"),
        Some(reason.clone()),
    ))
    .expect("건너뜀");
    assert_eq!(skip.instrument, instrument());
    assert_eq!(skip.reason, Some(reason));
    assert_eq!(skip.skipped_at, at());
    let responses = store.responses.read().expect("잠금").clone();
    assert_eq!(
        responses,
        vec![SignalResponse::new(
            snap("snap-1"),
            SignalResponseKind::Skipped,
            None,
            at()
        )]
    );
    assert_eq!(store.skips.read().expect("잠금").len(), 1);
}

#[test]
fn skipping_again_keeps_the_first_response_and_still_records_the_skip() {
    let store = Store {
        heads: heads(),
        ..Store::default()
    };
    for _ in 0_u8..2 {
        block_on(SkipSignalOccurrence::new(&store, &FixedClock).execute(
            instrument(),
            snap("snap-1"),
            None,
        ))
        .expect("건너뜀");
    }
    assert_eq!(store.responses.read().expect("잠금").len(), 1);
    assert_eq!(store.skips.read().expect("잠금").len(), 2);
}

#[test]
fn a_snapshot_of_another_instrument_is_rejected_without_writing() {
    let store = Store {
        heads: heads(),
        ..Store::default()
    };
    let result = block_on(SkipSignalOccurrence::new(&store, &FixedClock).execute(
        instrument(),
        snap("snap-other"),
        None,
    ));
    assert_eq!(result, Err(SkipOccurrenceError::UnknownSnapshot));
    assert!(store.responses.read().expect("잠금").is_empty());
    assert!(store.skips.read().expect("잠금").is_empty());
}

#[test]
fn a_failed_response_write_does_not_hide_the_signal() {
    let store = Store {
        heads: heads(),
        response_fail: Some(broken()),
        ..Store::default()
    };
    let result = block_on(SkipSignalOccurrence::new(&store, &FixedClock).execute(
        instrument(),
        snap("snap-1"),
        None,
    ));
    assert_eq!(result, Err(SkipOccurrenceError::Storage(broken())));
    assert!(store.skips.read().expect("잠금").is_empty());
}

#[test]
fn a_failed_snapshot_read_is_a_storage_error() {
    let store = Store {
        heads_fail: Some(broken()),
        ..Store::default()
    };
    let result = block_on(SkipSignalOccurrence::new(&store, &FixedClock).execute(
        instrument(),
        snap("snap-1"),
        None,
    ));
    assert_eq!(result, Err(SkipOccurrenceError::Storage(broken())));
}

#[test]
fn execution_without_a_current_signal_records_nothing() {
    let store = Store {
        heads: heads(),
        ..Store::default()
    };
    let proposal = ProposalId::new(ClientOrderId::try_new("p-1").expect("제안"));
    let link =
        block_on(RecordSignalExecution::new(&store, &FixedClock).execute(&instrument(), proposal))
            .expect("실행 기록");
    assert_eq!(link, ExecutionLink::NoLinkedSignal);
    assert!(store.responses.read().expect("잠금").is_empty());
}

#[test]
fn scorecard_without_snapshots_is_reported_as_no_signals() {
    let store = Store::default();
    assert_eq!(
        block_on(GetRuleSignalScorecard::new(&store).execute()),
        Ok(RuleScorecardView::NoSignals)
    );
}

#[test]
fn scorecard_read_failure_is_a_storage_error_not_an_empty_card() {
    let store = Store {
        heads_fail: Some(broken()),
        ..Store::default()
    };
    assert_eq!(
        block_on(GetRuleSignalScorecard::new(&store).execute()),
        Err(RuleScorecardError::Storage(broken()))
    );
}

#[test]
fn scorecard_with_snapshots_counts_pending_horizons() {
    let date = CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(1),
    )
    .expect("날짜");
    let store = Store {
        entries: vec![RuleScorecardEntry {
            direction: RuleSignalDirection::Sell,
            rule_version: RuleVersion::current(),
            signal_date: date,
            response: None,
            outcomes: Vec::new(),
        }],
        ..Store::default()
    };
    let Ok(RuleScorecardView::Ready(card)) =
        block_on(GetRuleSignalScorecard::new(&store).execute())
    else {
        panic!("성적표");
    };
    let sell = card.directions().get(1).expect("매도");
    assert_eq!(*sell.signals().as_usize(), 1);
    let pending: Vec<(OutcomeHorizon, usize)> = sell
        .horizons()
        .iter()
        .map(|score| (score.horizon(), *score.pending().as_usize()))
        .collect();
    assert_eq!(
        pending,
        vec![
            (OutcomeHorizon::Five, 1),
            (OutcomeHorizon::Twenty, 1),
            (OutcomeHorizon::Sixty, 1)
        ]
    );
}
