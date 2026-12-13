use super::{DiagnosticsLog, LOG_FILE, append_line, format_line};
use application::{
    BrokerCall, CallMethod, CallResult, Clock, DiagnosticEvent, DiagnosticText, DiagnosticsSink,
    HttpStatus, HttpStatusCode, PortError, PortErrorKind, ReadEndpoint, ResponseMismatch,
    RetryDelay, SyncDiagnosis, SyncFailureReason, SyncJob, SyncResult, TokenIssue,
    TransportFailure, UnavailableCause,
};
use domain::{Nanosecond, OffsetSeconds, SpanSeconds, TimeSpan, Timestamp, UnixSeconds};
use std::sync::Arc;

fn at() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_800_000_000),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("time")
}

struct Fixed;
impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        at()
    }
}

fn call(result: CallResult, code: Option<&str>) -> DiagnosticEvent {
    DiagnosticEvent::BrokerCall(BrokerCall {
        method: CallMethod::Get,
        path: DiagnosticText::new("/api/v1/holdings"),
        result,
        code: code.map(DiagnosticText::new),
        request: code.map(|_code| DiagnosticText::new("req-731")),
        duration: TimeSpan::try_new(SpanSeconds::new(1), Nanosecond::new(234_000_000)).ok(),
    })
}

fn sync(job: SyncJob, result: SyncResult, errors: Vec<PortError>) -> DiagnosticEvent {
    DiagnosticEvent::Sync(SyncDiagnosis {
        job,
        result,
        errors,
    })
}

#[test]
fn every_event_is_one_line_with_a_kst_timestamp() {
    let schema = PortError::new(
        ReadEndpoint::Holdings,
        HttpStatus::Success,
        PortErrorKind::InvalidResponse(ResponseMismatch::Schema),
    );
    let cases = [
        (
            call(CallResult::Status(HttpStatusCode::new(200)), None),
            "2027-01-15T17:00:00+09:00 toss-call GET /api/v1/holdings status=200 ms=1234",
        ),
        (
            call(
                CallResult::Status(HttpStatusCode::new(401)),
                Some("invalid-token"),
            ),
            "2027-01-15T17:00:00+09:00 toss-call GET /api/v1/holdings status=401 code=invalid-token request=req-731 ms=1234",
        ),
        (
            call(CallResult::Transport(TransportFailure::Timeout), None),
            "2027-01-15T17:00:00+09:00 toss-call GET /api/v1/holdings transport=timeout ms=1234",
        ),
        (
            DiagnosticEvent::ResponseRejected {
                endpoint: ReadEndpoint::BuyingPower,
                mismatch: ResponseMismatch::Schema,
                detail: DiagnosticText::new("data: missing field `cashBuyingPower`"),
            },
            "2027-01-15T17:00:00+09:00 toss-response endpoint=BuyingPower mismatch=Schema detail=\"data: missing field `cashBuyingPower`\"",
        ),
        (
            DiagnosticEvent::TokenIssue(TokenIssue::Issued),
            "2027-01-15T17:00:00+09:00 toss-token result=issued",
        ),
        (
            DiagnosticEvent::TokenIssue(TokenIssue::InvalidResponse(DiagnosticText::new(
                "data: unknown variant <value>, expected `Bearer`",
            ))),
            "2027-01-15T17:00:00+09:00 toss-token result=invalid-response detail=\"data: unknown variant <value>, expected `Bearer`\"",
        ),
        (
            sync(SyncJob::Portfolio, SyncResult::Failed, vec![schema]),
            "2027-01-15T17:00:00+09:00 sync job=portfolio result=failed errors=[Holdings:InvalidResponse(Schema)]",
        ),
        (
            sync(SyncJob::InstrumentMaster, SyncResult::Complete, Vec::new()),
            "2027-01-15T17:00:00+09:00 sync job=instrument-master result=complete",
        ),
    ];
    for (event, expected) in cases {
        let line = format_line(at(), &event);
        assert_eq!(line, expected);
        assert!(!line.contains('\n'));
    }
}

#[test]
fn the_last_portfolio_sync_decides_the_failure_reason() {
    let directory = testkit::canonical_temp_dir()
        .expect("temp")
        .join(format!("sc-diag-reason-{}", std::process::id()));
    let last = {
        let log = DiagnosticsLog::start(directory.clone(), Arc::new(Fixed));
        assert_eq!(log.portfolio_failure(), None);
        let network = PortError::new(
            ReadEndpoint::Accounts,
            HttpStatus::NotReceived,
            PortErrorKind::Unavailable {
                cause: UnavailableCause::Network,
                retry: RetryDelay::Unknown,
            },
        );
        log.record(&sync(SyncJob::Portfolio, SyncResult::Failed, vec![network]));
        assert_eq!(log.portfolio_failure(), Some(SyncFailureReason::Network));
        log.record(&sync(
            SyncJob::Transactions,
            SyncResult::Complete,
            Vec::new(),
        ));
        assert_eq!(log.portfolio_failure(), Some(SyncFailureReason::Network));
        log.record(&sync(
            SyncJob::Portfolio,
            SyncResult::AccessBlocked,
            Vec::new(),
        ));
        assert_eq!(
            log.portfolio_failure(),
            Some(SyncFailureReason::AccessDenied)
        );
        log.record(&sync(SyncJob::Portfolio, SyncResult::Partial, Vec::new()));
        log.portfolio_failure()
    };
    let _removed = std::fs::remove_dir_all(&directory);
    assert_eq!(last, None);
}

#[test]
fn the_log_file_rotates_once_it_reaches_the_cap() {
    let directory = testkit::canonical_temp_dir()
        .expect("temp")
        .join(format!("sc-diag-rotate-{}", std::process::id()));
    let _cleared = std::fs::remove_dir_all(&directory);
    for index in 0_u8..5_u8 {
        append_line(&directory, &format!("line-{index}-{}", "x".repeat(20)), 64).expect("append");
    }
    let current = std::fs::read_to_string(directory.join(LOG_FILE)).expect("current");
    let rotated = std::fs::read_to_string(directory.join("diagnostics.log.1")).expect("rotated");
    assert_eq!(current.lines().count(), 2);
    assert!(current.starts_with("line-4-") || current.starts_with("line-3-"));
    assert!(rotated.lines().count() >= 2);
    assert!(u64::try_from(current.len()).expect("length") < 128);
    let _removed = std::fs::remove_dir_all(&directory);
}

#[test]
fn scheduled_job_runs_and_full_inspection_get_their_own_lines() {
    use crate::platform::job_settings::job_diagnosis;
    use scheduler::{JobError, JobExecutionRecord, JobRunDetail, JobRunOutcome, ScheduledJobId};
    let record = |id, outcome| JobExecutionRecord {
        id,
        scheduled_for: at(),
        evaluated_at: at(),
        outcome,
    };
    let cases = [
        (
            record(
                ScheduledJobId::DailyValuationSnapshot,
                JobRunOutcome::Executed(JobRunDetail::new("valuation_recorded", 1)),
            ),
            "2027-01-15T17:00:00+09:00 job id=daily_valuation_snapshot result=executed summary=valuation_recorded processed=1",
        ),
        (
            record(
                ScheduledJobId::MorningBriefing,
                JobRunOutcome::SkippedMissedWindow,
            ),
            "2027-01-15T17:00:00+09:00 job id=morning_briefing result=skipped-missed-window",
        ),
        (
            record(
                ScheduledJobId::EstimateCycle,
                JobRunOutcome::DeferredByAiQueue { resumes_at: None },
            ),
            "2027-01-15T17:00:00+09:00 job id=estimate_cycle result=deferred",
        ),
        (
            record(
                ScheduledJobId::EstimateResolution,
                JobRunOutcome::Failed(JobError::PortUnavailable(String::from("market-calendar"))),
            ),
            "2027-01-15T17:00:00+09:00 job id=estimate_resolution result=failed reason=port-unavailable:market-calendar",
        ),
    ];
    for (input, expected) in cases {
        assert_eq!(
            format_line(at(), &DiagnosticEvent::Job(job_diagnosis(&input))),
            expected
        );
    }
    assert_eq!(
        format_line(
            at(),
            &sync(
                SyncJob::TransactionsFullInspection,
                SyncResult::Complete,
                Vec::new()
            )
        ),
        "2027-01-15T17:00:00+09:00 sync job=transactions-full-inspection result=complete"
    );
}

#[test]
fn a_closed_day_valuation_run_writes_a_market_closed_line_instead_of_a_failure() {
    use crate::platform::job_settings::job_diagnosis;
    use scheduler::{
        DailyValuationJob, DailyValuationPort, JobError, JobExecutionRecord, JobRunOutcome,
        ScheduledJob, ScheduledJobId, TodayValuation,
    };
    struct ClosedToday;
    impl DailyValuationPort for ClosedToday {
        fn record_today(
            &self,
            _now: Timestamp,
        ) -> impl Future<Output = Result<TodayValuation, JobError>> + Send {
            std::future::ready(Ok(TodayValuation::MarketClosed))
        }
        fn missing_days(
            &self,
            _now: Timestamp,
        ) -> impl Future<Output = Result<Vec<domain::CalendarDate>, JobError>> + Send {
            std::future::ready(Ok(Vec::new()))
        }
        fn recompute_day(
            &self,
            _day: domain::CalendarDate,
        ) -> impl Future<Output = Result<(), JobError>> + Send {
            std::future::ready(Ok(()))
        }
    }
    let outcome =
        tauri::async_runtime::block_on(DailyValuationJob::new(Arc::new(ClosedToday)).run(at()))
            .map_or_else(JobRunOutcome::Failed, JobRunOutcome::Executed);
    let record = JobExecutionRecord {
        id: ScheduledJobId::DailyValuationSnapshot,
        scheduled_for: at(),
        evaluated_at: at(),
        outcome,
    };
    assert_eq!(
        format_line(at(), &DiagnosticEvent::Job(job_diagnosis(&record))),
        "2027-01-15T17:00:00+09:00 job id=daily_valuation_snapshot result=executed summary=market_closed processed=0"
    );
}

fn later(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_800_000_000_i64.checked_add(seconds).expect("시각")),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("time")
}

#[test]
fn successful_calls_become_one_line_per_window_while_failures_stay_immediate() {
    use super::{CallRouting, CallTally};
    let mut tally = CallTally::default();
    let ok = call(CallResult::Status(HttpStatusCode::new(200)), None);
    assert_eq!(tally.observe(at(), &ok), (CallRouting::Tallied, None));
    assert_eq!(tally.observe(later(60), &ok), (CallRouting::Tallied, None));
    let failed = call(
        CallResult::Status(HttpStatusCode::new(500)),
        Some("server-error"),
    );
    assert_eq!(
        tally.observe(later(90), &failed),
        (CallRouting::WriteNow, None)
    );
    let timeout = call(CallResult::Transport(TransportFailure::Timeout), None);
    assert_eq!(
        tally.observe(later(95), &timeout),
        (CallRouting::WriteNow, None)
    );
    let (routing, summary) = tally.observe(later(1_800), &ok);
    assert_eq!(routing, CallRouting::Tallied);
    assert_eq!(
        summary.as_deref(),
        Some("2027-01-15T17:30:00+09:00 toss-calls ok minutes=30 GET /api/v1/holdings=2")
    );
    let sync_line = sync(SyncJob::Portfolio, SyncResult::Complete, Vec::new());
    assert_eq!(
        tally.observe(later(1_900), &sync_line),
        (CallRouting::WriteNow, None)
    );
    assert_eq!(
        tally.flush(later(2_000)).as_deref(),
        Some("2027-01-15T17:33:20+09:00 toss-calls ok minutes=3 GET /api/v1/holdings=1")
    );
    assert_eq!(tally.flush(later(2_100)), None);
}

#[test]
fn dropping_the_log_writes_every_queued_line_before_returning() {
    let directory = testkit::canonical_temp_dir()
        .expect("temp")
        .join(format!("sc-diag-drop-{}", std::process::id()));
    let _cleared = std::fs::remove_dir_all(&directory);
    {
        let log = DiagnosticsLog::start(directory.clone(), Arc::new(Fixed));
        for _ in 0_u16..200_u16 {
            log.record(&sync(SyncJob::Portfolio, SyncResult::Partial, Vec::new()));
        }
    }
    let written = std::fs::read_to_string(directory.join(LOG_FILE)).expect("log");
    let _removed = std::fs::remove_dir_all(&directory);
    assert_eq!(written.lines().count(), 200);
}

#[test]
fn a_failed_chat_turn_is_one_line_with_reason_decode_kind_size_and_last_tool_only() {
    use application::{
        ChatFailureDiagnosis, ChatFailureReason, StreamFailure, StreamFailureKind, StreamLineBytes,
    };
    let cases = [
        (
            ChatFailureDiagnosis {
                reason: ChatFailureReason::InvalidResponse(ResponseMismatch::Schema),
                stream: Some(
                    StreamFailure::new(StreamFailureKind::LineTooLong)
                        .with_line_bytes(StreamLineBytes::new(101_911)),
                ),
                last_tool: Some(DiagnosticText::new("get_candles")),
            },
            "2027-01-15T17:00:00+09:00 chat-turn result=failed reason=InvalidResponse(Schema) stream=line-too-long line_bytes=101911 last_tool=\"get_candles\"",
        ),
        (
            ChatFailureDiagnosis {
                reason: ChatFailureReason::InvalidResponse(ResponseMismatch::Validation),
                stream: Some(StreamFailure::new(StreamFailureKind::IsolationRegressed)),
                last_tool: None,
            },
            "2027-01-15T17:00:00+09:00 chat-turn result=failed reason=InvalidResponse(Validation) stream=isolation-regressed",
        ),
        (
            ChatFailureDiagnosis {
                reason: ChatFailureReason::ProviderUnavailable,
                stream: None,
                last_tool: None,
            },
            "2027-01-15T17:00:00+09:00 chat-turn result=failed reason=ProviderUnavailable",
        ),
    ];
    for (diagnosis, expected) in cases {
        let line = format_line(at(), &DiagnosticEvent::ChatTurnFailed(diagnosis));
        assert_eq!(line, expected);
        assert!(!line.contains('\n'));
    }
}

#[test]
fn quota_numbers_and_connection_holds_are_written_as_numbers_only() {
    use super::{CallRouting, CallTally};
    use application::{CollectedCount, QuotaCount, RateQuota, SourceCall};
    let quota = RateQuota {
        limit: Some(QuotaCount::new(5)),
        remaining: Some(QuotaCount::new(0)),
        reset: None,
        retry_after: Some(QuotaCount::new(2)),
    };
    let hold = TimeSpan::try_new(SpanSeconds::new(4), Nanosecond::new(0)).expect("hold");
    let cases = [
        (
            call(
                CallResult::StatusWithQuota(HttpStatusCode::new(429), quota),
                Some("rate-limit-exceeded"),
            ),
            "2027-01-15T17:00:00+09:00 toss-call GET /api/v1/holdings status=429 limit=5 remaining=0 retry_after=2 code=rate-limit-exceeded request=req-731 ms=1234",
        ),
        (
            call(
                CallResult::StatusWithQuota(
                    HttpStatusCode::new(503),
                    RateQuota {
                        reset: Some(QuotaCount::new(30)),
                        ..RateQuota::default()
                    },
                ),
                None,
            ),
            "2027-01-15T17:00:00+09:00 toss-call GET /api/v1/holdings status=503 reset=30 ms=1234",
        ),
        (
            call(CallResult::Paused(hold), None),
            "2027-01-15T17:00:00+09:00 toss-call GET /api/v1/holdings circuit=open hold_s=4 ms=1234",
        ),
        (
            call(CallResult::Resumed(CollectedCount::new(812)), None),
            "2027-01-15T17:00:00+09:00 toss-call GET /api/v1/holdings circuit=closed skipped=812 ms=1234",
        ),
        (
            DiagnosticEvent::SourceCall(SourceCall {
                source: domain::DataSource::DartFundamentals,
                host: DiagnosticText::new("opendart.fss.or.kr"),
                result: CallResult::Paused(hold),
                duration: None,
            }),
            "2027-01-15T17:00:00+09:00 source-call source=DartFundamentals host=opendart.fss.or.kr circuit=open hold_s=4",
        ),
    ];
    let mut tally = CallTally::default();
    for (event, expected) in cases {
        assert_eq!(format_line(at(), &event), expected);
        assert_eq!(tally.observe(at(), &event), (CallRouting::WriteNow, None));
    }
}
