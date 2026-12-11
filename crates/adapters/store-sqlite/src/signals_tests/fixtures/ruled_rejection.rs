use super::ruled_commit::{RuledInputs, held_portfolio, ruled};
use super::{
    build_sell_signal, build_task_bundle, money, seed_submission, shifted_us, web_sources,
};
use crate::tests::{Fixture, clock, key, runtime};
use crate::{
    Database, DatabasePath, EstimateStore, SharedDatabase, SignalStore, SqliteRepositories,
};
use application::{
    AiRunId, EstimateCommitOutcome, EstimateSubmissionRepository, EvaluateSignalError,
    EvaluateSignals, EventBus, ReasoningEffort, SignalCommitOutcome, SignalInvalidationOutcome,
    SignalInvalidationRepository, SignalMutation, SignalRepository, SignalSnapshot,
    SignalSourceFacts, SystemFailure, SystemPort, SystemPortError,
};
use domain::{
    BuyRuleVerdict, BuySignalOccurrenceId, Currency, EstimateAssignments, EstimateSubmissionRecord,
    HistoricalSignal, HistoricalSignalOccurrence, InstrumentId, IssuedEstimateTaskId,
    OffsetSeconds, OrderSide, ResolvedOrderInstrument, RuleJudgement, SignalRule, StopJudgement,
    Timestamp, TrailingStopLine,
};
use std::future::Future;
use std::sync::RwLock;

struct Recorder<'a> {
    inner: &'a SqliteRepositories,
    captured: RwLock<Option<(SignalSnapshot, SignalMutation)>>,
}

impl SignalRepository for Recorder<'_> {
    async fn snapshot(&self, instrument: &InstrumentId) -> Result<SignalSnapshot, SystemPortError> {
        self.inner.snapshot(instrument).await
    }

    fn commit(
        &self,
        _instrument: &InstrumentId,
        expected: &SignalSnapshot,
        mutation: &SignalMutation,
    ) -> impl Future<Output = Result<SignalCommitOutcome, SystemPortError>> + Send {
        *self.captured.write().expect("기록") = Some((expected.clone(), mutation.clone()));
        std::future::ready(Ok(SignalCommitOutcome::Conflict))
    }

    async fn occurrences(
        &self,
        instrument: &InstrumentId,
        identity: &ResolvedOrderInstrument,
    ) -> Result<Vec<HistoricalSignalOccurrence>, SystemPortError> {
        self.inner.occurrences(instrument, identity).await
    }

    async fn sources(
        &self,
        task: &IssuedEstimateTaskId,
    ) -> Result<SignalSourceFacts, SystemPortError> {
        self.inner.sources(task).await
    }

    async fn current(
        &self,
        instrument: &InstrumentId,
    ) -> Result<Vec<HistoricalSignal>, SystemPortError> {
        self.inner.current(instrument).await
    }
}

impl SignalInvalidationRepository for Recorder<'_> {
    async fn invalidate(
        &self,
        instrument: &InstrumentId,
        expected: &SignalSnapshot,
    ) -> Result<SignalInvalidationOutcome, SystemPortError> {
        self.inner.invalidate(instrument, expected).await
    }
}

impl EstimateSubmissionRepository for Recorder<'_> {
    async fn submission_records(
        &self,
        instrument: &InstrumentId,
    ) -> Result<Vec<EstimateSubmissionRecord<AiRunId, ReasoningEffort>>, SystemPortError> {
        self.inner.submission_records(instrument).await
    }

    async fn assignments(&self) -> Result<EstimateAssignments<AiRunId>, SystemPortError> {
        self.inner.assignments().await
    }

    async fn commit_submission(
        &self,
        previous: &EstimateAssignments<AiRunId>,
        next: &EstimateAssignments<AiRunId>,
        records: &[EstimateSubmissionRecord<AiRunId, ReasoningEffort>],
    ) -> Result<EstimateCommitOutcome, SystemPortError> {
        self.inner.commit_submission(previous, next, records).await
    }
}

fn breached(line: &str) -> SignalRule {
    SignalRule::Conditions(RuleJudgement::from_parts(
        BuyRuleVerdict::Unmet,
        Vec::new(),
        StopJudgement::Breached(TrailingStopLine::new(money(line, Currency::Usd))),
    ))
}

fn tampered(
    mutation: &SignalMutation,
    change: impl Fn(&mut domain::StoredSignalEvidence),
) -> SignalMutation {
    let SignalMutation::Evaluate(evaluation) = mutation else {
        panic!("평가 변경 필요");
    };
    let mut changed = evaluation.clone();
    let evidence = changed.evidence.as_mut().expect("저장 근거");
    change(&mut evidence.signal);
    SignalMutation::Evaluate(changed)
}

fn shifted_offset(value: Timestamp) -> Timestamp {
    Timestamp::from_parts(
        value.utc_seconds(),
        value.nanosecond(),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn invalid_data() -> SystemPortError {
    SystemPortError::new(SystemPort::Repository, SystemFailure::InvalidData)
}

async fn captured_stop_commit(
    store: &SqliteRepositories,
    data: &RuledInputs,
    instrument: &InstrumentId,
) -> (SignalSnapshot, SignalMutation) {
    let recorder = Recorder {
        inner: store,
        captured: RwLock::new(None),
    };
    let attempted = EvaluateSignals::new(&recorder, data, &EventBus::default())
        .execute(
            instrument,
            shifted_us(61, 21_604),
            BuySignalOccurrenceId::try_new("occ-reject").expect("카드"),
        )
        .await;
    assert_eq!(attempted, Err(EvaluateSignalError::ConcurrentUpdate));
    recorder
        .captured
        .write()
        .expect("기록")
        .take()
        .expect("커밋 시도")
}

fn tampered_cases(mutation: &SignalMutation) -> [(&'static str, SignalMutation); 3] {
    [
        (
            "확률 규칙",
            tampered(mutation, |signal| signal.rule = SignalRule::Probability),
        ),
        (
            "다른 손절선",
            tampered(mutation, |signal| signal.rule = breached("96")),
        ),
        (
            "제출 시각 오프셋",
            tampered(mutation, |signal| {
                signal.evidence.submitted_at = shifted_offset(signal.evidence.submitted_at);
                signal.original.submitted_at = shifted_offset(signal.original.submitted_at);
            }),
        ),
    ]
}

#[test]
fn sqlite_commit_rejects_stop_evidence_that_does_not_replay_the_signal() {
    let bundle = build_task_bundle("ruled-reject", "AMZN", OrderSide::Sell);
    let (submission, _, _) = build_sell_signal(&bundle, "10", "5");
    let data = ruled(
        &bundle,
        held_portfolio(&bundle),
        OrderSide::Sell,
        breached("95"),
    );
    let dir = Fixture::new();
    let database = Database::open(&DatabasePath::new(dir.path()), &key(), &clock()).expect("DB");
    runtime().block_on(async {
        let issued = seed_submission(
            &EstimateStore::new(&database),
            &SignalStore::new(&database),
            "ruled-reject-task",
            &bundle,
            submission,
        )
        .await;
        SignalStore::new(&database)
            .save_sources(&issued, &web_sources().1)
            .await
            .expect("출처");
        let shared = SharedDatabase::new();
        assert!(shared.install(database).await.is_none());
        let store = SqliteRepositories::new(shared);
        let instrument = &bundle.master.row().instrument_id;
        let (expected, mutation) = captured_stop_commit(&store, &data, instrument).await;
        for (label, changed) in tampered_cases(&mutation) {
            assert_eq!(
                store.commit(instrument, &expected, &changed).await,
                Err(invalid_data()),
                "{label}"
            );
        }
        let Ok(SignalCommitOutcome::Applied(_)) =
            store.commit(instrument, &expected, &mutation).await
        else {
            panic!("조작하지 않은 근거는 저장된다");
        };
    });
}
