use std::future::Future;
use std::sync::{Arc, RwLock};

use application::{
    Clock, RecordOutcome, RetryDelay, SignalCommitOutcome, SignalMutation, SignalRepository,
    SignalResponseRepository, SignalRevision, SignalSnapshot, SignalSourceFacts, SystemFailure,
    SystemPort, SystemPortError,
};
use domain::{
    ClientOrderId, HistoricalSignal, HistoricalSignalOccurrence, InstrumentId,
    IssuedEstimateTaskId, Nanosecond, OffsetSeconds, ProposalId, ResolvedOrderInstrument,
    RuleScorecardEntry, RuleSnapshotHead, SignalResponse, Timestamp, UnixSeconds,
};

use super::SignalExecutionRecorder;
use crate::ipc::order_approval::SubmittedProposalFollowUp;
use crate::ipc::state::BoxFuture;
use crate::signal_flow::ProposalInstruments;

fn broken() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    )
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_795_564_800),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }
}

struct Lookup(Result<Option<InstrumentId>, SystemPortError>);

impl ProposalInstruments for Lookup {
    fn instrument_of(
        &self,
        _proposal: &ProposalId,
    ) -> BoxFuture<'_, Result<Option<InstrumentId>, SystemPortError>> {
        Box::pin(std::future::ready(self.0.clone()))
    }
}

#[derive(Default)]
struct Store {
    signal_fails: Option<SystemPortError>,
    responses: RwLock<Vec<SignalResponse>>,
}

impl SignalResponseRepository for Store {
    fn snapshot_heads(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Vec<RuleSnapshotHead>, SystemPortError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }

    fn record_response(
        &self,
        response: &SignalResponse,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
        self.responses.write().expect("잠금").push(response.clone());
        std::future::ready(Ok(RecordOutcome::Recorded))
    }

    fn scorecard_entries(
        &self,
    ) -> impl Future<Output = Result<Vec<RuleScorecardEntry>, SystemPortError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
}

impl SignalRepository for Store {
    fn snapshot(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<SignalSnapshot, SystemPortError>> + Send {
        std::future::ready(self.signal_fails.map_or_else(
            || {
                Ok(SignalSnapshot {
                    revision: SignalRevision::new(0),
                    submission: None,
                    current: None,
                })
            },
            Err,
        ))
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

fn proposal() -> ProposalId {
    ProposalId::new(ClientOrderId::try_new("p-1").expect("제안"))
}

fn outcome(seeded: Store, lookup: Lookup) -> (&'static str, usize) {
    let store = Arc::new(seeded);
    let recorder =
        SignalExecutionRecorder::new(Arc::clone(&store), Arc::new(FixedClock), Arc::new(lookup));
    let detail = tauri::async_runtime::block_on(recorder.record(proposal()));
    tauri::async_runtime::block_on(recorder.submitted(proposal()));
    (detail, store.responses.read().expect("잠금").len())
}

fn instrument() -> InstrumentId {
    InstrumentId::try_new("kr:005930").expect("종목")
}

#[test]
fn a_proposal_without_an_instrument_or_current_signal_is_left_unlinked() {
    assert_eq!(outcome(Store::default(), Lookup(Ok(None))), ("unlinked", 0));
    assert_eq!(
        outcome(Store::default(), Lookup(Ok(Some(instrument())))),
        ("unlinked", 0)
    );
}

#[test]
fn unreadable_proposals_or_signals_are_reported_as_failed_without_writing() {
    assert_eq!(
        outcome(Store::default(), Lookup(Err(broken()))),
        ("failed", 0)
    );
    assert_eq!(
        outcome(
            Store {
                signal_fails: Some(broken()),
                ..Store::default()
            },
            Lookup(Ok(Some(instrument())))
        ),
        ("failed", 0)
    );
}
