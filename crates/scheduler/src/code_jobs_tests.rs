use crate::TodayValuation;
use crate::fixture_tests::{date, kst, runtime, span_secs};
use crate::{
    BACKUP_RETENTION_DAYS, BackupResult, BackupRetention, CompactionResult, DailyBackupJob,
    DailyValuationJob, DailyValuationPort, DatabaseBackupPort, DisabledAiJobQueue,
    EstimateResolutionJob, EstimateResolutionPort, IntradayCompactionJob, IntradayCompactionPort,
    JobError, JobRegistry, JobRunOutcome, KstTimeOfDay, ResolutionTally, ScheduleRule,
    ScheduledJob, ScheduledJobId, Scheduler, SpecWatchPort, SpecWatchResult, StartupPolicy,
    TossSpecWatchJob,
};
use domain::{CalendarDate, KnownMarket, Timestamp};
use std::sync::Arc;
use testkit_ports::SteppedClock;
use tokio::sync::RwLock;

struct FixedSpec(SpecWatchResult);

impl SpecWatchPort for FixedSpec {
    fn check(
        &self,
        _now: Timestamp,
    ) -> impl Future<Output = Result<SpecWatchResult, JobError>> + Send {
        std::future::ready(Ok(self.0))
    }
}

#[test]
fn spec_watch_reports_changes_and_runs_daily() {
    runtime().block_on(async {
        let changed = TossSpecWatchJob::new(Arc::new(FixedSpec(SpecWatchResult::Changed)));
        let detail = changed.run(kst(2026, 11, 25, 7, 0)).await.expect("감시");
        assert_eq!(detail.summary_code, "spec_changed");
        assert_eq!(
            changed.default_config().schedule,
            ScheduleRule::DailyKst(KstTimeOfDay::try_new(7, 0).expect("시각"))
        );
        let unchanged = TossSpecWatchJob::new(Arc::new(FixedSpec(SpecWatchResult::Unchanged)));
        let unchanged_detail = unchanged.run(kst(2026, 11, 25, 7, 0)).await.expect("감시");
        assert_eq!(unchanged_detail.summary_code, "spec_unchanged");
    });
}

struct ScriptedBackup {
    result: BackupResult,
    seen: RwLock<Vec<BackupRetention>>,
}

impl DatabaseBackupPort for ScriptedBackup {
    async fn back_up(
        &self,
        _now: Timestamp,
        retention: BackupRetention,
    ) -> Result<BackupResult, JobError> {
        self.seen.write().await.push(retention);
        Ok(self.result)
    }
}

#[test]
fn backup_keeps_seven_days_and_fails_when_verification_fails() {
    runtime().block_on(async {
        let confirmed = Arc::new(ScriptedBackup {
            result: BackupResult::Confirmed { retained_copies: 7 },
            seen: RwLock::new(Vec::new()),
        });
        let detail = DailyBackupJob::new(Arc::clone(&confirmed))
            .run(kst(2026, 11, 25, 4, 0))
            .await
            .expect("백업");
        assert_eq!(detail.processed_items, 7);
        assert_eq!(confirmed.seen.read().await[0].days(), BACKUP_RETENTION_DAYS);
        let rejected = Arc::new(ScriptedBackup {
            result: BackupResult::VerificationFailed,
            seen: RwLock::new(Vec::new()),
        });
        let mut registry = JobRegistry::new();
        registry
            .register(DailyBackupJob::new(rejected))
            .expect("등록");
        let clock = Arc::new(SteppedClock::new(kst(2026, 11, 25, 3, 59)));
        let scheduler = Scheduler::new(Arc::clone(&clock), Arc::new(DisabledAiJobQueue), registry)
            .expect("스케줄러");
        clock.advance_to(kst(2026, 11, 25, 4, 0)).expect("시계");
        let report = scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Failed(JobError::ExecutionFailed(String::from(
                "backup_verification_failed"
            )))
        );
    });
}

#[derive(Default)]
struct RecordingCompaction {
    calls: RwLock<Vec<CompactionCall>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompactionCall {
    Compact(Timestamp),
    Vacuum,
}

impl IntradayCompactionPort for RecordingCompaction {
    async fn compact_before(&self, cutoff: Timestamp) -> Result<CompactionResult, JobError> {
        self.calls
            .write()
            .await
            .push(CompactionCall::Compact(cutoff));
        Ok(CompactionResult { compacted_days: 2 })
    }

    async fn incremental_vacuum(&self) -> Result<(), JobError> {
        self.calls.write().await.push(CompactionCall::Vacuum);
        Ok(())
    }
}

#[test]
fn compaction_cuts_thirty_days_back_and_vacuums_afterwards() {
    runtime().block_on(async {
        let port = Arc::new(RecordingCompaction::default());
        let job = IntradayCompactionJob::new(Arc::clone(&port));
        let detail = job.run(kst(2026, 11, 25, 3, 30)).await.expect("축소");
        assert_eq!(detail.processed_items, 2);
        let calls = port.calls.read().await.clone();
        assert_eq!(
            calls,
            vec![
                CompactionCall::Compact(kst(2026, 10, 26, 3, 30)),
                CompactionCall::Vacuum
            ]
        );
    });
}

struct ScriptedValuation {
    missing: Vec<CalendarDate>,
    failing: Option<CalendarDate>,
    recorded: RwLock<Vec<Timestamp>>,
    recomputed: RwLock<Vec<CalendarDate>>,
}

impl ScriptedValuation {
    fn new(missing: Vec<CalendarDate>, failing: Option<CalendarDate>) -> Self {
        Self {
            missing,
            failing,
            recorded: RwLock::new(Vec::new()),
            recomputed: RwLock::new(Vec::new()),
        }
    }
}

impl DailyValuationPort for ScriptedValuation {
    async fn record_today(&self, now: Timestamp) -> Result<TodayValuation, JobError> {
        self.recorded.write().await.push(now);
        Ok(TodayValuation::Recorded)
    }

    fn missing_days(
        &self,
        _now: Timestamp,
    ) -> impl Future<Output = Result<Vec<CalendarDate>, JobError>> + Send {
        std::future::ready(Ok(self.missing.clone()))
    }

    async fn recompute_day(&self, day: CalendarDate) -> Result<(), JobError> {
        self.recomputed.write().await.push(day);
        if self.failing == Some(day) {
            return Err(JobError::StorageFailure(String::from("recompute")));
        }
        Ok(())
    }
}

#[test]
fn valuation_recomputes_missing_days_and_records_today_only_after_sixteen() {
    runtime().block_on(async {
        let missing = vec![date(2026, 11, 20), date(2026, 11, 21)];
        let morning = Arc::new(ScriptedValuation::new(missing.clone(), None));
        let job = DailyValuationJob::new(Arc::clone(&morning));
        assert_eq!(job.startup_policy(), StartupPolicy::RunAtStartup);
        let detail = job.run(kst(2026, 11, 25, 9, 0)).await.expect("평가");
        assert_eq!(detail.processed_items, 2);
        assert_eq!(morning.recorded.read().await.len(), 0);
        assert_eq!(*morning.recomputed.read().await, missing);
        let evening = Arc::new(ScriptedValuation::new(Vec::new(), None));
        DailyValuationJob::new(Arc::clone(&evening))
            .run(kst(2026, 11, 25, 16, 0))
            .await
            .expect("평가");
        assert_eq!(evening.recorded.read().await.len(), 1);
    });
}

#[test]
fn valuation_keeps_going_after_a_failed_day_and_reports_the_failure() {
    runtime().block_on(async {
        let missing = vec![date(2026, 11, 20), date(2026, 11, 21)];
        let port = Arc::new(ScriptedValuation::new(
            missing.clone(),
            Some(date(2026, 11, 20)),
        ));
        let result = DailyValuationJob::new(Arc::clone(&port))
            .run(kst(2026, 11, 25, 9, 0))
            .await;
        assert_eq!(
            result,
            Err(JobError::StorageFailure(String::from("recompute")))
        );
        assert_eq!(*port.recomputed.read().await, missing);
    });
}

struct EdgeFailingValuation {
    today: Option<JobError>,
    missing: Vec<CalendarDate>,
    failing: Vec<CalendarDate>,
    finished: std::sync::atomic::AtomicUsize,
}

impl EdgeFailingValuation {
    fn new(
        today: Option<JobError>,
        missing: Vec<CalendarDate>,
        failing: Vec<CalendarDate>,
    ) -> Self {
        Self {
            today,
            missing,
            failing,
            finished: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn finished(&self) -> usize {
        self.finished.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl DailyValuationPort for EdgeFailingValuation {
    fn record_today(
        &self,
        _now: Timestamp,
    ) -> impl Future<Output = Result<TodayValuation, JobError>> + Send {
        std::future::ready(self.today.clone().map_or(Ok(TodayValuation::Recorded), Err))
    }

    fn missing_days(
        &self,
        _now: Timestamp,
    ) -> impl Future<Output = Result<Vec<CalendarDate>, JobError>> + Send {
        std::future::ready(Ok(self.missing.clone()))
    }

    fn recompute_day(
        &self,
        day: CalendarDate,
    ) -> impl Future<Output = Result<(), JobError>> + Send {
        std::future::ready(if self.failing.contains(&day) {
            Err(JobError::ExecutionFailed(format!("edge:{day:?}")))
        } else {
            Ok(())
        })
    }

    fn finish_backfill(&self) -> impl Future<Output = ()> + Send {
        let _seen = self
            .finished
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::future::ready(())
    }
}

#[test]
fn valuation_failure_names_the_failed_day_count_and_first_and_last_failed_days() {
    runtime().block_on(async {
        let first = date(2026, 11, 20);
        let middle = date(2026, 11, 23);
        let last = date(2026, 11, 24);
        let port = Arc::new(EdgeFailingValuation::new(
            None,
            vec![first, date(2026, 11, 21), middle, last],
            vec![first, middle, last],
        ));
        let result = DailyValuationJob::new(Arc::clone(&port))
            .run(kst(2026, 11, 25, 9, 0))
            .await;
        assert_eq!(
            result,
            Err(JobError::ExecutionFailed(format!(
                "edge:{first:?} failed_days=3 first_failed_day={first:?} last_failed_day={last:?}"
            )))
        );
        assert_eq!(port.finished(), 1, "실패한 실행도 백필을 끝낸다");
    });
}

#[test]
fn valuation_failure_keeps_today_and_backfill_reasons_apart() {
    runtime().block_on(async {
        let day = date(2026, 11, 24);
        let both = Arc::new(EdgeFailingValuation::new(
            Some(JobError::ExecutionFailed(String::from("today-broken"))),
            vec![day],
            vec![day],
        ));
        let result = DailyValuationJob::new(Arc::clone(&both))
            .run(kst(2026, 11, 25, 16, 0))
            .await;
        assert_eq!(
            result,
            Err(JobError::ExecutionFailed(format!(
                "today:today-broken backfill:edge:{day:?} failed_days=1 first_failed_day={day:?} last_failed_day={day:?}"
            )))
        );
        let today_only = Arc::new(EdgeFailingValuation::new(
            Some(JobError::ExecutionFailed(String::from("today-broken"))),
            vec![day],
            Vec::new(),
        ));
        let alone = DailyValuationJob::new(Arc::clone(&today_only))
            .run(kst(2026, 11, 25, 16, 0))
            .await;
        assert_eq!(
            alone,
            Err(JobError::ExecutionFailed(String::from("today-broken"))),
            "오늘 기록만 실패하면 백필 날짜를 붙이지 않는다"
        );
        let healthy = Arc::new(EdgeFailingValuation::new(None, vec![day], Vec::new()));
        let detail = DailyValuationJob::new(Arc::clone(&healthy))
            .run(kst(2026, 11, 25, 9, 0))
            .await
            .expect("성공");
        assert_eq!(detail.processed_items, 1);
        assert_eq!(healthy.finished(), 1, "성공한 실행도 백필을 끝낸다");
    });
}

struct ClosedTodayValuation {
    missing: Vec<CalendarDate>,
    failing: Vec<CalendarDate>,
    asked: std::sync::atomic::AtomicUsize,
    recomputed: RwLock<Vec<CalendarDate>>,
}

impl ClosedTodayValuation {
    fn new(missing: Vec<CalendarDate>, failing: Vec<CalendarDate>) -> Self {
        Self {
            missing,
            failing,
            asked: std::sync::atomic::AtomicUsize::new(0),
            recomputed: RwLock::new(Vec::new()),
        }
    }

    fn asked(&self) -> usize {
        self.asked.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl DailyValuationPort for ClosedTodayValuation {
    fn record_today(
        &self,
        _now: Timestamp,
    ) -> impl Future<Output = Result<TodayValuation, JobError>> + Send {
        let _seen = self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::future::ready(Ok(TodayValuation::MarketClosed))
    }

    fn missing_days(
        &self,
        _now: Timestamp,
    ) -> impl Future<Output = Result<Vec<CalendarDate>, JobError>> + Send {
        std::future::ready(Ok(self.missing.clone()))
    }

    async fn recompute_day(&self, day: CalendarDate) -> Result<(), JobError> {
        self.recomputed.write().await.push(day);
        if self.failing.contains(&day) {
            return Err(JobError::ExecutionFailed(format!("edge:{day:?}")));
        }
        Ok(())
    }
}

#[test]
fn valuation_on_a_closed_day_without_backfill_skips_as_market_closed() {
    runtime().block_on(async {
        let port = Arc::new(ClosedTodayValuation::new(Vec::new(), Vec::new()));
        let detail = DailyValuationJob::new(Arc::clone(&port))
            .run(kst(2026, 12, 12, 16, 0))
            .await
            .expect("휴장일은 실패가 아니다");
        assert_eq!(detail.summary_code, "market_closed");
        assert_eq!(detail.processed_items, 0);
        assert_eq!(port.asked(), 1);
        assert!(port.recomputed.read().await.is_empty());
    });
}

#[test]
fn valuation_on_a_closed_day_still_backfills_missing_days() {
    runtime().block_on(async {
        let missing = vec![date(2026, 12, 10), date(2026, 12, 11)];
        let port = Arc::new(ClosedTodayValuation::new(missing.clone(), Vec::new()));
        let detail = DailyValuationJob::new(Arc::clone(&port))
            .run(kst(2026, 12, 12, 16, 0))
            .await
            .expect("휴장일 백필");
        assert_eq!(detail.summary_code, "market_closed");
        assert_eq!(detail.processed_items, 2);
        assert_eq!(*port.recomputed.read().await, missing);
    });
}

#[test]
fn valuation_on_a_closed_day_reports_backfill_failure_without_a_today_prefix() {
    runtime().block_on(async {
        let day = date(2026, 12, 11);
        let port = Arc::new(ClosedTodayValuation::new(vec![day], vec![day]));
        let result = DailyValuationJob::new(Arc::clone(&port))
            .run(kst(2026, 12, 12, 16, 0))
            .await;
        assert_eq!(
            result,
            Err(JobError::ExecutionFailed(format!(
                "edge:{day:?} failed_days=1 first_failed_day={day:?} last_failed_day={day:?}"
            )))
        );
    });
}

#[test]
fn valuation_recorded_today_keeps_the_recorded_summary() {
    runtime().block_on(async {
        let port = Arc::new(ScriptedValuation::new(vec![date(2026, 11, 24)], None));
        let detail = DailyValuationJob::new(Arc::clone(&port))
            .run(kst(2026, 11, 25, 16, 0))
            .await
            .expect("평가");
        assert_eq!(detail.summary_code, "valuation_recorded");
        assert_eq!(detail.processed_items, 2);
        assert_eq!(port.recorded.read().await.len(), 1);
    });
}

struct CountingResolution(RwLock<Vec<Timestamp>>);

impl EstimateResolutionPort for CountingResolution {
    async fn resolve_due(&self, now: Timestamp) -> Result<ResolutionTally, JobError> {
        self.0.write().await.push(now);
        Ok(ResolutionTally {
            resolved: 3,
            ongoing: 1,
            unavailable: 0,
            brier: domain::BrierTally::default(),
        })
    }
}

#[test]
fn estimate_resolution_runs_after_each_close_and_catches_up_at_startup() {
    runtime().block_on(async {
        let port = Arc::new(CountingResolution(RwLock::new(Vec::new())));
        let domestic = EstimateResolutionJob::domestic(Arc::clone(&port));
        let us = EstimateResolutionJob::us(Arc::clone(&port));
        assert_eq!(domestic.id(), ScheduledJobId::EstimateResolution);
        assert_eq!(us.id(), ScheduledJobId::UsEstimateResolution);
        assert_eq!(
            domestic.default_config().schedule,
            ScheduleRule::AfterMarketClose {
                market: KnownMarket::Kr,
                delay: span_secs(2_400),
                fallback: KstTimeOfDay::try_new(16, 10).expect("시각"),
            }
        );
        assert_eq!(
            us.default_config().schedule,
            ScheduleRule::AfterMarketClose {
                market: KnownMarket::Us,
                delay: span_secs(1_800),
                fallback: KstTimeOfDay::try_new(6, 30).expect("시각"),
            }
        );
        let mut registry = JobRegistry::new();
        registry.register(domestic).expect("등록");
        registry.register(us).expect("등록");
        let clock = Arc::new(SteppedClock::new(kst(2026, 11, 25, 12, 0)));
        let scheduler = Scheduler::new(Arc::clone(&clock), Arc::new(DisabledAiJobQueue), registry)
            .expect("스케줄러");
        let report = scheduler.tick_once().await;
        assert_eq!(report.records.len(), 1);
        assert_eq!(report.records[0].id, ScheduledJobId::EstimateResolution);
        clock.advance_by(span_secs(4 * 3_600 + 600)).expect("시계");
        let after_close = scheduler.tick_once().await;
        assert_eq!(after_close.records.len(), 1);
        assert_eq!(port.0.read().await.len(), 2);
    });
}

struct FailingBackup;

impl DatabaseBackupPort for FailingBackup {
    fn back_up(
        &self,
        _now: Timestamp,
        _retention: BackupRetention,
    ) -> impl Future<Output = Result<BackupResult, JobError>> + Send {
        std::future::ready(Err(crate::backup_failed("directory:io-2")))
    }
}

#[test]
fn backup_failure_keeps_the_failed_check_in_the_reason() {
    runtime().block_on(async {
        let mut registry = JobRegistry::new();
        registry
            .register(DailyBackupJob::new(Arc::new(FailingBackup)))
            .expect("등록");
        let clock = Arc::new(SteppedClock::new(kst(2026, 12, 12, 3, 59)));
        let scheduler = Scheduler::new(Arc::clone(&clock), Arc::new(DisabledAiJobQueue), registry)
            .expect("스케줄러");
        clock.advance_to(kst(2026, 12, 12, 4, 0)).expect("시계");
        let report = scheduler.tick_once().await;
        assert_eq!(
            report.records[0].outcome,
            JobRunOutcome::Failed(JobError::ExecutionFailed(String::from(
                "backup_failed:directory:io-2"
            )))
        );
    });
}

#[test]
fn backup_failure_reasons_separate_verification_from_operation() {
    assert_eq!(
        crate::backup_verification_failed("audit_chain:rejected"),
        JobError::ExecutionFailed(String::from(
            "backup_verification_failed:audit_chain:rejected"
        ))
    );
    assert_eq!(
        crate::backup_failed("prepare:io-2"),
        JobError::ExecutionFailed(String::from("backup_failed:prepare:io-2"))
    );
}
