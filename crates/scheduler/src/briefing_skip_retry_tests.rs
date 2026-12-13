use crate::fixture_tests::{kst, runtime};
use crate::{BriefingJob, BriefingPort, BriefingRunResult, JobError, ScheduledJob};
use domain::{BriefingKind, Timestamp};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

struct SequencedBriefing {
    results: RwLock<VecDeque<BriefingRunResult>>,
    calls: RwLock<Vec<BriefingKind>>,
}

impl SequencedBriefing {
    fn new(results: &[BriefingRunResult]) -> Arc<Self> {
        Arc::new(Self {
            results: RwLock::new(results.iter().copied().collect()),
            calls: RwLock::new(Vec::new()),
        })
    }

    async fn call_count(&self) -> usize {
        self.calls.read().await.len()
    }
}

impl BriefingPort for SequencedBriefing {
    async fn run(
        &self,
        kind: BriefingKind,
        _now: Timestamp,
    ) -> Result<BriefingRunResult, JobError> {
        self.calls.write().await.push(kind);
        Ok(self
            .results
            .write()
            .await
            .pop_front()
            .unwrap_or(BriefingRunResult::Failed))
    }
}

fn job(kind: BriefingKind, port: &Arc<SequencedBriefing>) -> BriefingJob<SequencedBriefing> {
    let built = match kind {
        BriefingKind::Morning => BriefingJob::morning(Arc::clone(port)),
        BriefingKind::ClosingReview => BriefingJob::closing_review(Arc::clone(port)),
        BriefingKind::PreUsMarket => BriefingJob::pre_us_market(Arc::clone(port)),
    };
    built.with_retry_pause(Duration::ZERO)
}

async fn run_once(
    kind: BriefingKind,
    at: Timestamp,
    results: &[BriefingRunResult],
) -> (Result<crate::JobRunDetail, JobError>, usize) {
    let port = SequencedBriefing::new(results);
    let outcome = job(kind, &port).run(at).await;
    (outcome, port.call_count().await)
}

fn market_closed() -> crate::JobRunDetail {
    crate::JobRunDetail::new("market_closed", 0)
}

fn finished_first() -> crate::JobRunDetail {
    crate::JobRunDetail::new("briefing_finished", 1)
}

#[test]
fn briefings_on_a_saturday_skip_without_calling_the_ai() {
    runtime().block_on(async {
        for (kind, at) in [
            (BriefingKind::Morning, kst(2026, 11, 28, 8, 20)),
            (BriefingKind::ClosingReview, kst(2026, 11, 28, 15, 50)),
            (BriefingKind::PreUsMarket, kst(2026, 11, 28, 22, 50)),
            (BriefingKind::PreUsMarket, kst(2026, 11, 29, 22, 50)),
        ] {
            let (outcome, calls) = run_once(kind, at, &[BriefingRunResult::Completed]).await;
            assert_eq!(outcome, Ok(market_closed()), "{kind:?}");
            assert_eq!(calls, 0, "{kind:?}");
        }
    });
}

#[test]
fn briefings_on_a_shared_public_holiday_skip_without_calling_the_ai() {
    runtime().block_on(async {
        for (kind, at) in [
            (BriefingKind::Morning, kst(2026, 12, 25, 8, 20)),
            (BriefingKind::ClosingReview, kst(2026, 12, 25, 15, 50)),
            (BriefingKind::PreUsMarket, kst(2026, 12, 25, 22, 50)),
        ] {
            let (outcome, calls) = run_once(kind, at, &[BriefingRunResult::Completed]).await;
            assert_eq!(outcome, Ok(market_closed()), "{kind:?}");
            assert_eq!(calls, 0, "{kind:?}");
        }
    });
}

#[test]
fn briefings_on_an_open_weekday_still_run() {
    runtime().block_on(async {
        for (kind, at) in [
            (BriefingKind::Morning, kst(2026, 11, 25, 8, 20)),
            (BriefingKind::ClosingReview, kst(2026, 11, 25, 15, 50)),
            (BriefingKind::PreUsMarket, kst(2026, 11, 25, 22, 50)),
        ] {
            let (outcome, calls) = run_once(kind, at, &[BriefingRunResult::Completed]).await;
            assert_eq!(outcome, Ok(finished_first()), "{kind:?}");
            assert_eq!(calls, 1, "{kind:?}");
        }
    });
}

#[test]
fn a_korean_only_holiday_skips_domestic_briefings_but_runs_the_us_check() {
    runtime().block_on(async {
        let completed = [BriefingRunResult::Completed];
        let (morning, morning_calls) =
            run_once(BriefingKind::Morning, kst(2026, 9, 24, 8, 20), &completed).await;
        assert_eq!(morning, Ok(market_closed()));
        assert_eq!(morning_calls, 0);
        let (closing, closing_calls) = run_once(
            BriefingKind::ClosingReview,
            kst(2026, 9, 24, 15, 50),
            &completed,
        )
        .await;
        assert_eq!(closing, Ok(market_closed()));
        assert_eq!(closing_calls, 0);
        let (pre_us, pre_us_calls) = run_once(
            BriefingKind::PreUsMarket,
            kst(2026, 9, 24, 22, 50),
            &completed,
        )
        .await;
        assert_eq!(pre_us, Ok(finished_first()));
        assert_eq!(pre_us_calls, 1);
    });
}

#[test]
fn a_us_only_holiday_skips_the_us_check_but_runs_domestic_briefings() {
    runtime().block_on(async {
        let completed = [BriefingRunResult::Completed];
        let (morning, morning_calls) =
            run_once(BriefingKind::Morning, kst(2026, 11, 26, 8, 20), &completed).await;
        assert_eq!(morning, Ok(finished_first()));
        assert_eq!(morning_calls, 1);
        let (closing, closing_calls) = run_once(
            BriefingKind::ClosingReview,
            kst(2026, 11, 26, 15, 50),
            &completed,
        )
        .await;
        assert_eq!(closing, Ok(finished_first()));
        assert_eq!(closing_calls, 1);
        let (pre_us, pre_us_calls) = run_once(
            BriefingKind::PreUsMarket,
            kst(2026, 11, 26, 22, 50),
            &completed,
        )
        .await;
        assert_eq!(pre_us, Ok(market_closed()));
        assert_eq!(pre_us_calls, 0);
    });
}

#[test]
fn a_transient_failure_then_success_is_retried_once_and_reports_attempt_two() {
    runtime().block_on(async {
        let (outcome, calls) = run_once(
            BriefingKind::Morning,
            kst(2026, 11, 25, 8, 20),
            &[
                BriefingRunResult::FailedTransient,
                BriefingRunResult::Completed,
            ],
        )
        .await;
        assert_eq!(
            outcome,
            Ok(crate::JobRunDetail::new("briefing_finished", 1)
                .on_attempt(crate::JobAttempt::Retry))
        );
        assert_eq!(calls, 2);
    });
}

#[test]
fn two_transient_failures_fail_after_exactly_two_calls() {
    runtime().block_on(async {
        let (outcome, calls) = run_once(
            BriefingKind::ClosingReview,
            kst(2026, 11, 25, 15, 50),
            &[
                BriefingRunResult::FailedTransient,
                BriefingRunResult::FailedTransient,
                BriefingRunResult::Completed,
            ],
        )
        .await;
        assert_eq!(
            outcome,
            Err(JobError::ExecutionFailed(String::from(
                "briefing_failed attempt=2"
            )))
        );
        assert_eq!(calls, 2);
    });
}

#[test]
fn a_transient_failure_then_a_permanent_failure_fails_after_two_calls() {
    runtime().block_on(async {
        let (outcome, calls) = run_once(
            BriefingKind::PreUsMarket,
            kst(2026, 11, 25, 22, 50),
            &[
                BriefingRunResult::FailedTransient,
                BriefingRunResult::Failed,
            ],
        )
        .await;
        assert_eq!(
            outcome,
            Err(JobError::ExecutionFailed(String::from(
                "briefing_failed attempt=2"
            )))
        );
        assert_eq!(calls, 2);
    });
}

#[test]
fn a_permanent_failure_is_not_retried() {
    runtime().block_on(async {
        let (outcome, calls) = run_once(
            BriefingKind::Morning,
            kst(2026, 11, 25, 8, 20),
            &[BriefingRunResult::Failed, BriefingRunResult::Completed],
        )
        .await;
        assert_eq!(
            outcome,
            Err(JobError::ExecutionFailed(String::from("briefing_failed")))
        );
        assert_eq!(calls, 1);
    });
}

#[test]
fn the_retry_waits_for_the_injected_pause_before_the_second_call() {
    runtime().block_on(async {
        let port = SequencedBriefing::new(&[
            BriefingRunResult::FailedTransient,
            BriefingRunResult::Completed,
        ]);
        let retrying =
            BriefingJob::morning(Arc::clone(&port)).with_retry_pause(Duration::from_secs(30));
        let cut_short = tokio::time::timeout(
            Duration::from_millis(50),
            retrying.run(kst(2026, 11, 25, 8, 20)),
        )
        .await;
        assert!(cut_short.is_err(), "재시도 전 대기 중이어야 한다");
        assert_eq!(port.call_count().await, 1);
    });
}

#[test]
fn the_default_retry_pause_is_a_few_seconds() {
    assert_eq!(crate::BRIEFING_RETRY_PAUSE, Duration::from_secs(5));
}
