use crate::ports::{PortTypes, Ports};
use application::MarketInfo as _;
use application::{
    CheckTossSpec, FullInspectionRun, HoldingsBriefingMaterial, IntradayReviewOutcome,
    IntradayReviewSubject, RunFullInspection, RunIntradayReview, RunStructuredBriefing, SecretKey,
    SecretStore, SpecDriftStatus, StructuredBriefingOutcome, TakeValuationSnapshot,
    TossSpecBaseline, TossSpecSource, TransactionSchedule,
};
use domain::{
    BriefingKind, CalendarDate, InspectionRangeDays, KnownMarket, SnapshotCalendar, SnapshotError,
    Timestamp,
};
use scheduler::JobAttempt;
use scheduler::{
    BackupResult, BackupRetention, BriefingPort, BriefingRunResult, CompactionResult,
    DatabaseBackupPort, IntradayCompactionPort, JobError, SpecWatchPort, SpecWatchResult,
    TransactionSyncPort, TransactionSyncTally,
};
use scheduler::{
    DailyValuationPort, EstimateResolutionPort, IntradayReviewPort, ResolutionTally,
    TodayValuation, WatchCause,
};
use std::marker::PhantomData;
use std::sync::Arc;
use store_sqlite::SqliteRepositories;
use tauri::{AppHandle, Manager, Runtime};

pub const FULL_INSPECTION_RANGE_DAYS: u32 = u32::MAX;

pub struct AppStoredJobs<R: Runtime, P: PortTypes> {
    app: AppHandle<R>,
    repositories: SqliteRepositories,
    ports: PhantomData<fn() -> P>,
}

impl<R: Runtime, P: PortTypes> std::fmt::Debug for AppStoredJobs<R, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppStoredJobs").finish_non_exhaustive()
    }
}

impl<R: Runtime, P: PortTypes> AppStoredJobs<R, P> {
    #[must_use]
    pub const fn new(app: AppHandle<R>, repositories: SqliteRepositories) -> Self {
        Self {
            app,
            repositories,
            ports: PhantomData,
        }
    }

    fn estimate_flow(&self) -> Option<crate::estimate_flow::EstimateFlowSlot> {
        self.app
            .try_state::<crate::estimate_flow::EstimateFlowSlot>()
            .map(|state| state.inner().clone())
    }

    async fn record_from_closes(
        &self,
        account: &domain::AccountId,
        now: Timestamp,
    ) -> Result<(), JobError> {
        let book = self
            .app
            .try_state::<Arc<crate::performance_book::PerformanceBook>>()
            .map(|state| Arc::clone(state.inner()))
            .ok_or_else(|| JobError::PortUnavailable(String::from("valuation-closes")))?;
        let recorded = book
            .record_day_from_closes(&self.repositories, account, now)
            .await
            .map_err(JobError::ExecutionFailed)?;
        if recorded == crate::performance_book::DayRecord::Deferred {
            self.retry_daily_valuation_later();
        }
        Ok(())
    }

    fn retry_daily_valuation_later(&self) {
        let Some(triggers) = self
            .app
            .try_state::<Arc<scheduler::JobTriggers>>()
            .map(|state| Arc::clone(state.inner()))
        else {
            return;
        };
        let _task = tauri::async_runtime::spawn(async move {
            let mut waited = 0_u64;
            for minutes in crate::performance_book::DEFERRED_RETRY_MINUTES {
                let pause = minutes.saturating_sub(waited);
                waited = minutes;
                tokio::time::sleep(std::time::Duration::from_secs(pause.saturating_mul(60))).await;
                triggers.trigger(scheduler::ScheduledJobId::DailyValuationSnapshot);
            }
        });
    }

    fn retry_estimate_cycle_later(&self, resumes_at: Option<Timestamp>, now: Timestamp) {
        let Some(triggers) = self
            .app
            .try_state::<Arc<scheduler::JobTriggers>>()
            .map(|state| Arc::clone(state.inner()))
        else {
            return;
        };
        let wait_secs = resumes_at.map_or(300_u64, |target| {
            let diff = target
                .utc_seconds()
                .as_i64()
                .saturating_sub(*now.utc_seconds().as_i64());
            u64::try_from(diff.clamp(30, 1_800)).ok().unwrap_or(300)
        });
        let _task = tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(wait_secs)).await;
            triggers.trigger(scheduler::ScheduledJobId::EstimateCycle);
        });
    }

    fn refresh_performance(&self) {
        let Some(book) = self
            .app
            .try_state::<Arc<crate::performance_book::PerformanceBook>>()
            .map(|state| Arc::clone(state.inner()))
        else {
            return;
        };
        let Ok(ports) = self.ports() else {
            return;
        };
        let Some(account) = ports.saved_accounts.current().into_iter().next() else {
            return;
        };
        let rows = self.repositories.clone();
        let _task = tauri::async_runtime::spawn(async move {
            book.refresh(&rows, &account).await;
        });
    }

    fn ports(&self) -> Result<tauri::State<'_, Ports<P>>, JobError> {
        self.app
            .try_state::<Ports<P>>()
            .ok_or_else(|| JobError::PortUnavailable(String::from("ports")))
    }

    fn performance_book(&self) -> Result<Arc<crate::performance_book::PerformanceBook>, JobError> {
        self.app
            .try_state::<Arc<crate::performance_book::PerformanceBook>>()
            .map(|state| Arc::clone(state.inner()))
            .ok_or_else(|| JobError::PortUnavailable(String::from("performance-book")))
    }
}

fn backfill_job_error(error: crate::performance_book::BackfillError) -> JobError {
    match error {
        crate::performance_book::BackfillError::Storage(storage_error)
        | crate::performance_book::BackfillError::Recompute(
            application::PerformanceRunError::Repository(storage_error),
        ) => storage(storage_error),
        crate::performance_book::BackfillError::FutureOrToday(_)
        | crate::performance_book::BackfillError::Recompute(_)
        | crate::performance_book::BackfillError::DateMismatch { .. } => {
            JobError::ExecutionFailed(format!("valuation-backfill:{error:?}"))
        }
    }
}

const fn price_basis_gap(error: &application::ValuationSnapshotError) -> PriceBasisGap {
    match error {
        application::ValuationSnapshotError::PriceBasisDefinitionPending
        | application::ValuationSnapshotError::Snapshot(
            SnapshotError::MissingPrice | SnapshotError::InvalidCandle,
        ) => PriceBasisGap::UseSessionCloses,
        application::ValuationSnapshotError::Repository(_)
        | application::ValuationSnapshotError::MissingPortfolio
        | application::ValuationSnapshotError::UnavailablePortfolio
        | application::ValuationSnapshotError::Snapshot(_) => PriceBasisGap::Unrelated,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PriceBasisGap {
    UseSessionCloses,
    Unrelated,
}

fn storage(error: impl std::fmt::Debug) -> JobError {
    JobError::StorageFailure(format!("{error:?}"))
}

impl<R: Runtime, P: PortTypes> IntradayCompactionPort for AppStoredJobs<R, P> {
    async fn compact_before(&self, _cutoff: Timestamp) -> Result<CompactionResult, JobError> {
        let ports = self.ports()?;
        let _written = self
            .repositories
            .compact_intraday(ports.clock.as_ref())
            .await
            .map_err(storage)?;
        Ok(CompactionResult { compacted_days: 1 })
    }

    async fn incremental_vacuum(&self) -> Result<(), JobError> {
        self.repositories
            .reclaim_space()
            .await
            .map(|_written| ())
            .map_err(storage)
    }
}

impl<R: Runtime, P: PortTypes> scheduler::NewsRetentionPort for AppStoredJobs<R, P> {
    async fn prune_expired_news(&self) -> Result<u32, JobError> {
        let ports = self.ports()?;
        let removed = application::PruneCollectedNews {
            store: &self.repositories,
            clock: ports.clock.as_ref(),
        }
        .run()
        .await
        .map_err(storage)?;
        Ok(*removed.as_u32())
    }
}

impl<R: Runtime, P: PortTypes> DatabaseBackupPort for AppStoredJobs<R, P> {
    async fn back_up(
        &self,
        _now: Timestamp,
        _retention: BackupRetention,
    ) -> Result<BackupResult, JobError> {
        let ports = self.ports()?;
        let key = ports
            .secrets
            .load(SecretKey::DatabaseEncryptionKey)
            .await
            .map_err(storage)?
            .ok_or_else(|| JobError::PortUnavailable(String::from("database-key")))?;
        let directory = self
            .app
            .path()
            .app_data_dir()
            .map_err(|_error| JobError::PortUnavailable(String::from("app-data-dir")))?
            .join("backups");
        match self
            .repositories
            .back_up(directory, &key, ports.clock.as_ref())
            .await
        {
            Ok(_outcome) => Ok(BackupResult::Confirmed { retained_copies: 1 }),
            Err(failure) => Err(match failure.kind() {
                application::BackupFailureKind::Verification => {
                    scheduler::backup_verification_failed(&failure.code())
                }
                application::BackupFailureKind::Operation => {
                    scheduler::backup_failed(&failure.code())
                }
            }),
        }
    }
}

impl<R: Runtime, P: PortTypes> TransactionSyncPort for AppStoredJobs<R, P> {
    async fn sync_all(&self, _now: Timestamp) -> Result<TransactionSyncTally, JobError> {
        let ports = self.ports()?;
        let range_limit = InspectionRangeDays::try_new(FULL_INSPECTION_RANGE_DAYS)
            .map_err(|error| JobError::ExecutionFailed(format!("{error:?}")))?;
        let recent = TransactionSchedule {
            broker: ports.broker_read.as_ref(),
            repository: &self.repositories,
            inspections: &self.repositories,
            clock: ports.clock.as_ref(),
            events: &ports.events,
        };
        let full = RunFullInspection {
            broker: ports.broker_read.as_ref(),
            repository: &self.repositories,
            inspections: &self.repositories,
            clock: ports.clock.as_ref(),
            events: &ports.events,
        };
        let mut tally = TransactionSyncTally::default();
        let mut first_failure = None;
        for account in &ports.saved_accounts.current() {
            let synced = recent.sync_recent(account).await;
            crate::diagnostics_log::record(&application::DiagnosticEvent::Sync(
                application::SyncDiagnosis {
                    job: application::SyncJob::Transactions,
                    result: match &synced {
                        Ok(_delivery) => application::SyncResult::Complete,
                        Err(_error) => application::SyncResult::Failed,
                    },
                    errors: Vec::new(),
                },
            ));
            match synced {
                Ok(_delivery) => tally.recent_synced = tally.recent_synced.saturating_add(1),
                Err(error) => first_failure = first_failure.or_else(|| Some(storage(error))),
            }
            let inspected = full.run_full_inspection(account, range_limit).await.outcome;
            record_full_inspection(&inspected);
            match inspected {
                Ok(FullInspectionRun::Completed { .. }) => {
                    tally.full_inspections_completed =
                        tally.full_inspections_completed.saturating_add(1);
                }
                Ok(FullInspectionRun::AlreadyCompletedToday) => {}
                Err(error) => {
                    first_failure = first_failure
                        .or_else(|| Some(JobError::ExecutionFailed(format!("{error:?}"))));
                }
            }
        }
        first_failure.map_or(Ok(tally), Err)
    }
}

fn record_full_inspection<E>(inspected: &Result<FullInspectionRun, E>) {
    let result = match inspected {
        Ok(FullInspectionRun::Completed { .. }) => application::SyncResult::Complete,
        Ok(FullInspectionRun::AlreadyCompletedToday) => return,
        Err(_error) => application::SyncResult::Failed,
    };
    crate::diagnostics_log::record(&application::DiagnosticEvent::Sync(
        application::SyncDiagnosis {
            job: application::SyncJob::TransactionsFullInspection,
            result,
            errors: Vec::new(),
        },
    ));
}

pub struct AppSpecWatch<R: Runtime, P: PortTypes, S> {
    stored: AppStoredJobs<R, P>,
    source: Arc<S>,
    baseline: TossSpecBaseline,
}

impl<R: Runtime, P: PortTypes, S> std::fmt::Debug for AppSpecWatch<R, P, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppSpecWatch").finish_non_exhaustive()
    }
}

impl<R: Runtime, P: PortTypes, S: TossSpecSource> AppSpecWatch<R, P, S> {
    #[must_use]
    pub const fn new(
        stored: AppStoredJobs<R, P>,
        source: Arc<S>,
        baseline: TossSpecBaseline,
    ) -> Self {
        Self {
            stored,
            source,
            baseline,
        }
    }
}

impl<R: Runtime, P: PortTypes, S: TossSpecSource> SpecWatchPort for AppSpecWatch<R, P, S> {
    async fn check(&self, _now: Timestamp) -> Result<SpecWatchResult, JobError> {
        let ports = self.stored.ports()?;
        let report = CheckTossSpec::new(
            self.source.as_ref(),
            &self.stored.repositories,
            ports.clock.as_ref(),
            &ports.events,
        )
        .check(&self.baseline)
        .await
        .map_err(storage)?;
        match report.record.status() {
            SpecDriftStatus::Aligned => Ok(SpecWatchResult::Unchanged),
            SpecDriftStatus::DriftDetected { .. } => Ok(SpecWatchResult::Changed),
            SpecDriftStatus::CheckFailed(error) => {
                Err(JobError::ExecutionFailed(format!("{error:?}")))
            }
        }
    }
}

impl<R: Runtime, P: PortTypes> BriefingPort for AppStoredJobs<R, P> {
    async fn run(&self, kind: BriefingKind, now: Timestamp) -> Result<BriefingRunResult, JobError> {
        self.run_attempt(kind, now, JobAttempt::First).await
    }

    async fn run_attempt(
        &self,
        kind: BriefingKind,
        _now: Timestamp,
        attempt: JobAttempt,
    ) -> Result<BriefingRunResult, JobError> {
        let ports = self.ports()?;
        let accounts = ports.saved_accounts.current();
        let market = self
            .app
            .try_state::<crate::broker_link::BrokerMarketTools>()
            .map_or_else(
                crate::broker_link::BrokerMarketTools::unconnected,
                |state| state.inner().clone(),
            );
        let material = HoldingsBriefingMaterial {
            portfolios: ports.portfolios.as_ref(),
            received: &self.repositories,
            collected: &self.repositories,
            rates: &self.repositories,
            overview: &market,
            calendars: ports.market_info.as_ref(),
            accounts: &accounts,
        };
        let before = crate::ai_runtime::cli_versions::start_block_mark();
        let report = RunStructuredBriefing {
            ai: ports.ai_provider.as_ref(),
            repository: &self.repositories,
            material: &material,
            reader: &crate::platform::briefing_reply::JsonBriefingReplyReader,
            clock: ports.clock.as_ref(),
            events: &ports.events,
        }
        .execute(kind)
        .await
        .map_err(storage)?;
        let start_block = crate::ai_runtime::cli_versions::start_block_mark().cause_since(before);
        match report.outcome {
            StructuredBriefingOutcome::Completed(_) => Ok(BriefingRunResult::Completed),
            StructuredBriefingOutcome::Failed(_) => {
                let result = briefing_failure_result(report.diagnosis);
                crate::platform::briefing_failure::record_briefing_failure_after_gate_for(
                    &self.app,
                    kind,
                    report.diagnosis,
                    start_block,
                    failed_attempt(attempt, result),
                );
                Ok(result)
            }
        }
    }
}

#[must_use]
pub const fn failed_attempt(
    attempt: JobAttempt,
    result: BriefingRunResult,
) -> crate::platform::briefing_failure::FailedAttempt {
    use crate::platform::briefing_failure::FailedAttempt;
    match (attempt, result) {
        (JobAttempt::Retry, _) => FailedAttempt::Retry,
        (JobAttempt::First, BriefingRunResult::FailedTransient) => FailedAttempt::BeforeRetry,
        (JobAttempt::First, BriefingRunResult::Failed | BriefingRunResult::Completed) => {
            FailedAttempt::Only
        }
    }
}

#[must_use]
pub fn briefing_failure_result(
    diagnosis: Option<application::BriefingDiagnosis>,
) -> BriefingRunResult {
    match diagnosis.map(application::BriefingDiagnosis::retry) {
        Some(application::BriefingRetry::Transient) => BriefingRunResult::FailedTransient,
        Some(application::BriefingRetry::Permanent) | None => BriefingRunResult::Failed,
    }
}

pub(crate) async fn missing_days_across_accounts<Store, Portfolios>(
    store: &Store,
    portfolios: &Portfolios,
    accounts: &[domain::AccountId],
    now: Timestamp,
) -> Result<Vec<CalendarDate>, JobError>
where
    Store: application::SettledRowsSource + application::ValuationRepository,
    Portfolios: application::PortfolioRepository,
{
    let mut missing = std::collections::BTreeSet::new();
    for account in accounts {
        let dates =
            crate::performance_book::missing_days_for_account(store, portfolios, account, now)
                .await
                .map_err(storage)?;
        missing.extend(dates);
    }
    Ok(missing.into_iter().collect())
}

pub(crate) async fn missing_days_for_backfill_run<Store, Portfolios>(
    book: &crate::performance_book::PerformanceBook,
    stores: (&Store, &Portfolios),
    accounts: &[domain::AccountId],
    now: Timestamp,
) -> Result<Vec<CalendarDate>, JobError>
where
    Store: application::SettledRowsSource + application::ValuationRepository,
    Portfolios: application::PortfolioRepository,
{
    let (store, portfolios) = stores;
    book.begin_backfill_run().await;
    let missing = missing_days_across_accounts(store, portfolios, accounts, now).await;
    match &missing {
        Ok(days) if !days.is_empty() => {}
        Ok(_) | Err(_) => book.end_backfill_run().await,
    }
    missing
}

pub(crate) async fn recompute_day_across_accounts<Store, Portfolios>(
    book: &crate::performance_book::PerformanceBook,
    stores: (&Store, &Portfolios),
    accounts: &[domain::AccountId],
    events: &application::EventBus,
    day: CalendarDate,
) -> Result<(), JobError>
where
    Store: application::SettledRowsSource + application::ValuationRepository,
    Portfolios: application::PortfolioRepository,
{
    let (store, portfolios) = stores;
    let mut first_failure = None;
    for account in accounts {
        match book.backfill_day(store, portfolios, account, day).await {
            Ok(crate::performance_book::BackfillOutcome::Recorded) => {
                let _delivery =
                    events.publish(domain::DomainEvent::ValuationSnapshotTaken(account.clone()));
            }
            Ok(
                crate::performance_book::BackfillOutcome::AlreadyRecorded
                | crate::performance_book::BackfillOutcome::ClosedDay
                | crate::performance_book::BackfillOutcome::BeforeAccountActivity,
            ) => {}
            Err(error) => {
                first_failure = first_failure.or_else(|| Some(backfill_job_error(error)));
            }
        }
    }
    first_failure.map_or(Ok(()), Err)
}

impl<R: Runtime, P: PortTypes> DailyValuationPort for AppStoredJobs<R, P> {
    async fn record_today(&self, now: Timestamp) -> Result<TodayValuation, JobError> {
        let ports = self.ports()?;
        let unavailable = |_error| JobError::PortUnavailable(String::from("market-calendar"));
        let kr = ports
            .market_info
            .calendar(KnownMarket::Kr)
            .await
            .map_err(unavailable)?;
        let us = ports
            .market_info
            .calendar(KnownMarket::Us)
            .await
            .map_err(unavailable)?;
        let calendar = match SnapshotCalendar::new(&kr, &us) {
            Ok(calendar) => calendar,
            Err(SnapshotError::ClosedDay) => return Ok(TodayValuation::MarketClosed),
            Err(error) => return Err(JobError::ExecutionFailed(format!("{error:?}"))),
        };
        let use_case = TakeValuationSnapshot::new(
            ports.portfolios.as_ref(),
            &self.repositories,
            &self.repositories,
            ports.clock.as_ref(),
            &ports.events,
        );
        let mut first_failure = None;
        for account in &ports.saved_accounts.current() {
            let observed = use_case.execute(account, &calendar).await;
            let outcome = match observed {
                Ok(_report) => Ok(()),
                Err(error) if price_basis_gap(&error) == PriceBasisGap::UseSessionCloses => {
                    self.record_from_closes(account, now).await
                }
                Err(error) => Err(JobError::ExecutionFailed(format!("{error:?}"))),
            };
            if let Err(error) = outcome {
                first_failure = first_failure.or(Some(error));
            }
        }
        first_failure.map_or(Ok(TodayValuation::Recorded), Err)
    }

    async fn missing_days(&self, now: Timestamp) -> Result<Vec<CalendarDate>, JobError> {
        let ports = self.ports()?;
        let accounts = ports.saved_accounts.current();
        if accounts.is_empty() {
            return Ok(Vec::new());
        }
        let book = self.performance_book()?;
        let missing = missing_days_for_backfill_run(
            book.as_ref(),
            (&self.repositories, ports.portfolios.as_ref()),
            &accounts,
            now,
        )
        .await?;
        if missing.is_empty() {
            self.refresh_performance();
        }
        Ok(missing)
    }

    async fn recompute_day(&self, day: CalendarDate) -> Result<(), JobError> {
        let ports = self.ports()?;
        let accounts = ports.saved_accounts.current();
        if accounts.is_empty() {
            return Ok(());
        }
        let book = self.performance_book()?;
        recompute_day_across_accounts(
            book.as_ref(),
            (&self.repositories, ports.portfolios.as_ref()),
            &accounts,
            &ports.events,
            day,
        )
        .await
    }

    async fn finish_backfill(&self) {
        if let Ok(book) = self.performance_book() {
            book.end_backfill_run().await;
        }
    }
}

impl<R: Runtime, P: PortTypes> IntradayReviewPort for AppStoredJobs<R, P> {
    async fn review(&self, cause: WatchCause, _now: Timestamp) -> Result<(), JobError> {
        let ports = self.ports()?;
        let subject = match cause {
            WatchCause::UrgentDisclosure(key) => IntradayReviewSubject::UrgentDisclosure(key),
            WatchCause::PriceMove(instrument) => IntradayReviewSubject::PriceMove(instrument),
            WatchCause::NewsSurge(instrument) => IntradayReviewSubject::NewsSurge(instrument),
        };
        if let Some(flow) = self.estimate_flow() {
            match flow.0.intraday(&subject).await? {
                application::SingleEstimateOutcome::Submitted
                | application::SingleEstimateOutcome::NotSubmitted => return Ok(()),
                application::SingleEstimateOutcome::NoTask
                | application::SingleEstimateOutcome::Failed => {}
            }
        }
        let report = RunIntradayReview {
            ai: ports.ai_provider.as_ref(),
            clock: ports.clock.as_ref(),
        }
        .execute_reported(&subject)
        .await;
        intraday_review_result(report)
    }
}

impl<R: Runtime, P: PortTypes> EstimateResolutionPort for AppStoredJobs<R, P> {
    async fn resolve_due(&self, now: Timestamp) -> Result<ResolutionTally, JobError> {
        use application::resolve_estimates::{ResolutionStatus, ResolveEstimates};
        let ports = self.ports()?;
        let slot = self
            .app
            .try_state::<crate::platform::resolution::ResolutionDataSlot>()
            .map(|state| state.inner().clone())
            .ok_or_else(|| JobError::PortUnavailable(String::from("resolution-data")))?;
        let directory = self
            .app
            .try_state::<crate::holdings_link::InstrumentDirectory>()
            .map_or_else(
                crate::holdings_link::InstrumentDirectory::default,
                |state| state.inner().clone(),
            );
        let data =
            crate::platform::resolution::EstimateResolutionData::new(slot.0.as_ref(), directory);
        let reports = ResolveEstimates::new(&self.repositories, &data, &ports.events)
            .execute(now)
            .await
            .map_err(storage)?;
        let mut tally = ResolutionTally::default();
        for report in reports {
            match report.status {
                ResolutionStatus::Resolved { brier, .. } => {
                    tally.resolved = tally.resolved.saturating_add(1);
                    tally.brier = brier
                        .and_then(|comparison| tally.brier.clone().with(comparison))
                        .unwrap_or_else(|| tally.brier.clone());
                }
                ResolutionStatus::AlreadyResolved => {
                    tally.resolved = tally.resolved.saturating_add(1);
                }
                ResolutionStatus::Ongoing => tally.ongoing = tally.ongoing.saturating_add(1),
                ResolutionStatus::Unavailable(_)
                | ResolutionStatus::Storage(_)
                | ResolutionStatus::Calibration(_)
                | ResolutionStatus::MissingFact
                | ResolutionStatus::Conflict => {
                    tally.unavailable = tally.unavailable.saturating_add(1);
                }
            }
        }
        Ok(tally)
    }
}

impl<R: Runtime, P: PortTypes> scheduler::RuleSignalResolutionPort for AppStoredJobs<R, P> {
    async fn resolve_market(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> Result<scheduler::RuleSignalResolutionTally, JobError> {
        let slot = self
            .app
            .try_state::<crate::platform::resolution::ResolutionDataSlot>()
            .map(|state| state.inner().clone())
            .ok_or_else(|| JobError::PortUnavailable(String::from("resolution-data")))?;
        let directory = self
            .app
            .try_state::<crate::holdings_link::InstrumentDirectory>()
            .map_or_else(
                crate::holdings_link::InstrumentDirectory::default,
                |state| state.inner().clone(),
            );
        let data = crate::platform::resolution::RuleOutcomeData::new(slot.0.as_ref(), directory);
        scheduler::resolve_rule_signals(&self.repositories, &data, market, now).await
    }
}

impl<R: Runtime, P: PortTypes> scheduler::WeeklyRuleSignalExportPort for AppStoredJobs<R, P> {
    async fn export(&self, _now: Timestamp) -> Result<u32, JobError> {
        let ports = self.ports()?;
        let data_dir = self
            .app
            .path()
            .app_data_dir()
            .map_err(|_error| JobError::PortUnavailable(String::from("app-data-dir")))?;
        let writer =
            crate::platform::rule_signal_export::AtomicRuleSignalExporter::from_app_data_dir(
                &data_dir,
            );
        let receipt =
            application::ExportRuleSignals::new(&self.repositories, &writer, ports.clock.as_ref())
                .execute()
                .await
                .map_err(storage)?;
        u32::try_from(*receipt.entry_count().as_usize())
            .map_err(|_error| JobError::ExecutionFailed(String::from("export-count-overflow")))
    }
}

impl<R: Runtime, P: PortTypes> scheduler::InstrumentEstimatePort for AppStoredJobs<R, P> {
    async fn estimate(
        &self,
        instruments: &[domain::InstrumentId],
        _now: Timestamp,
    ) -> Result<scheduler::EstimateCycleTally, JobError> {
        let flow = self
            .estimate_flow()
            .ok_or_else(|| JobError::PortUnavailable(String::from("estimate-flow")))?;
        flow.0.selected(instruments).await
    }
}

impl<R: Runtime, P: PortTypes> scheduler::EstimateCyclePort for AppStoredJobs<R, P> {
    async fn run_cycle(&self, now: Timestamp) -> Result<scheduler::EstimateCycleTally, JobError> {
        if let Some(deep) = self
            .app
            .try_state::<crate::deep_research_flow::DeepResearchFlowSlot>()
            .map(|state| state.inner().clone())
        {
            match deep.0.run_night_cycle().await? {
                crate::deep_research_flow::DeepResearchCycleOutcome::Ran(tally) => {
                    return Ok(tally);
                }
                crate::deep_research_flow::DeepResearchCycleOutcome::Paused {
                    tally,
                    resumes_at,
                } => {
                    self.retry_estimate_cycle_later(resumes_at, now);
                    return Ok(tally);
                }
                crate::deep_research_flow::DeepResearchCycleOutcome::OutsideNight => {}
            }
        }
        let flow = self
            .estimate_flow()
            .ok_or_else(|| JobError::PortUnavailable(String::from("estimate-flow")))?;
        flow.0.cycle().await
    }
}

impl<R: Runtime, P: PortTypes> scheduler::CandidateDiscoveryPort for AppStoredJobs<R, P> {
    async fn discover(
        &self,
        now: Timestamp,
    ) -> Result<scheduler::CandidateDiscoveryOutcome, JobError> {
        let reader = self
            .app
            .try_state::<crate::ipc::dashboard_research::DashboardReader>()
            .ok_or_else(|| JobError::PortUnavailable(String::from("dashboard-reader")))?;
        reader.discover_candidates(now).await
    }
}

impl<R: Runtime, P: PortTypes> scheduler::WeeklyReviewPort for AppStoredJobs<R, P> {
    async fn run_weekly_review(
        &self,
        now: Timestamp,
    ) -> Result<scheduler::WeeklyReviewJobOutcome, JobError> {
        crate::weekly_review_flow::run_weekly_review::<R, P>(&self.app, &self.repositories, now)
            .await
    }
}

impl<R: Runtime, P: PortTypes> scheduler::JournalReviewPort for AppStoredJobs<R, P> {
    async fn review_journal_day(
        &self,
        now: Timestamp,
    ) -> Result<scheduler::JournalReviewJobOutcome, JobError> {
        crate::journal_review_flow::run_journal_review::<R, P>(&self.app, &self.repositories, now)
            .await
    }
}

impl<R: Runtime, P: PortTypes> scheduler::SignalJudgmentPort for AppStoredJobs<R, P> {
    async fn judge(
        &self,
        market: KnownMarket,
        now: Timestamp,
    ) -> Result<scheduler::SignalJudgmentTally, JobError> {
        let pipeline = self
            .app
            .try_state::<Arc<crate::signal_flow::SignalPipelineSlot>>()
            .and_then(|slot| slot.bound())
            .ok_or_else(|| JobError::PortUnavailable(String::from("signal-pipeline")))?;
        let _synced = scheduler::PortfolioSyncPort::sync_all(
            &crate::platform::scheduling::AppPortfolioSync::<R, P>::new(self.app.clone()),
            now,
        )
        .await;
        let run = pipeline.judge(market).await?;
        for instrument in run.raised {
            let follow = Arc::clone(&pipeline);
            let _spawned = tauri::async_runtime::spawn(async move {
                follow.on_submitted(instrument).await;
            });
        }
        run.failure.map_or(Ok(run.tally), Err)
    }
}

fn intraday_review_result(report: application::IntradayReviewReport) -> Result<(), JobError> {
    let outcome = report.outcome;
    match outcome {
        IntradayReviewOutcome::Completed => Ok(()),
        IntradayReviewOutcome::IsolationRejected
        | IntradayReviewOutcome::ToolsUnavailable
        | IntradayReviewOutcome::RateLimited
        | IntradayReviewOutcome::ProviderUnavailable
        | IntradayReviewOutcome::PromptRejected => {
            Err(JobError::ExecutionFailed(report.provider.map_or_else(
                || format!("{outcome:?}"),
                |provider| {
                    format!(
                        "{outcome:?}:{}",
                        crate::platform::briefing_failure::provider_code(provider)
                    )
                },
            )))
        }
    }
}

#[cfg(test)]
mod intraday_result_tests;
