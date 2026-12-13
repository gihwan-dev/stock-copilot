use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock, RwLock};

use application::{
    BrokerCall, CallMethod, CallResult, ChatFailureDiagnosis, Clock, DiagnosticEvent,
    DiagnosticsSink, FeedDiagnosis, FeedFailure, FeedRunResult, JobDiagnosis, JobRunNote,
    MarketToolName, ParseDropDiagnosis, ParseDropReason, ParseDropSource, ParseDropStage,
    RateQuota, SourceCall, StreamFailureKind, SyncDiagnosis, SyncFailureReason, SyncJob,
    SyncResult, TokenIssue, ToolReadDiagnosis, ToolReadResult, TransportFailure,
    sync_failure_reason,
};
use domain::{TimeSpan, Timestamp};

use crate::ipc::briefing::kst_iso;

pub const LOG_FILE: &str = "diagnostics.log";
const ROTATED_FILE: &str = "diagnostics.log.1";
pub const LOG_LIMIT: u64 = 1_048_576;

static LOG: OnceLock<Arc<DiagnosticsLog>> = OnceLock::new();

pub fn install(log: &Arc<DiagnosticsLog>) {
    let _installed = LOG.set(Arc::clone(log));
}

pub fn record(event: &DiagnosticEvent) {
    if let Some(log) = LOG.get() {
        log.record(event);
    }
}

#[must_use]
pub fn parse_drops() -> Vec<ParseDropSummary> {
    LOG.get().map_or_else(Vec::new, |log| log.parse_drops())
}

pub const PARSE_DROP_LIMIT: usize = 32;

type ParseDropKey = (ParseDropSource, ParseDropStage, ParseDropReason);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseDropSummary {
    pub source: ParseDropSource,
    pub stage: ParseDropStage,
    pub reason: ParseDropReason,
    pub dropped_count: u32,
    pub last_seen_at: Timestamp,
    pub detail: String,
}

#[derive(Debug, Clone, Copy)]
pub struct GlobalDiagnostics;

impl DiagnosticsSink for GlobalDiagnostics {
    fn record(&self, event: &DiagnosticEvent) {
        record(event);
    }
}

pub struct DiagnosticsLog {
    clock: Arc<dyn Clock>,
    lines: Option<Sender<String>>,
    portfolio: RwLock<Option<SyncFailureReason>>,
    calls: RwLock<CallTally>,
    parse_drops: RwLock<std::collections::BTreeMap<ParseDropKey, ParseDropSummary>>,
    writer: Option<std::thread::JoinHandle<()>>,
}

pub const CALL_TALLY_SECONDS: i64 = 1_800;

#[derive(Debug, Default)]
pub struct CallTally {
    started: Option<Timestamp>,
    counts: std::collections::BTreeMap<String, u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallRouting {
    Tallied,
    WriteNow,
}

fn routine_call(event: &DiagnosticEvent) -> Option<String> {
    let DiagnosticEvent::BrokerCall(call) = event else {
        return None;
    };
    let CallResult::Status(status) = call.result else {
        return None;
    };
    let ok = (200..300).contains(status.as_u16()) && call.code.is_none();
    ok.then(|| {
        let method = match call.method {
            CallMethod::Get => "GET",
            CallMethod::Post => "POST",
        };
        format!("{method} {}", call.path.as_str())
    })
}

impl CallTally {
    pub fn observe(
        &mut self,
        at: Timestamp,
        event: &DiagnosticEvent,
    ) -> (CallRouting, Option<String>) {
        let due = self.started.is_some_and(|started| {
            at.utc_seconds()
                .as_i64()
                .saturating_sub(*started.utc_seconds().as_i64())
                >= CALL_TALLY_SECONDS
        });
        let summary = if due { self.flush(at) } else { None };
        match routine_call(event) {
            Some(key) => {
                if self.started.is_none() {
                    self.started = Some(at);
                }
                let count = self.counts.entry(key).or_insert(0);
                *count = count.saturating_add(1);
                (CallRouting::Tallied, summary)
            }
            None => (CallRouting::WriteNow, summary),
        }
    }

    pub fn flush(&mut self, at: Timestamp) -> Option<String> {
        let started = self.started.take()?;
        let parts: Vec<String> = self
            .counts
            .iter()
            .map(|(key, count)| format!("{key}={count}"))
            .collect();
        self.counts.clear();
        let minutes = at
            .utc_seconds()
            .as_i64()
            .saturating_sub(*started.utc_seconds().as_i64())
            .checked_div(60)
            .unwrap_or(0);
        Some(format!(
            "{} toss-calls ok minutes={minutes} {}",
            kst_iso(at).unwrap_or_else(|| String::from("unknown-time")),
            parts.join(" ")
        ))
    }
}

impl std::fmt::Debug for DiagnosticsLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DiagnosticsLog(<redacted>)")
    }
}

impl DiagnosticsLog {
    #[must_use]
    pub fn start(directory: PathBuf, clock: Arc<dyn Clock>) -> Arc<Self> {
        let (lines, received) = channel();
        let writer = std::thread::Builder::new()
            .name(String::from("diagnostics-log"))
            .spawn(move || write_lines(&directory, &received))
            .ok();
        Arc::new(Self {
            clock,
            lines: Some(lines),
            portfolio: RwLock::new(None),
            calls: RwLock::new(CallTally::default()),
            parse_drops: RwLock::new(std::collections::BTreeMap::new()),
            writer,
        })
    }

    #[must_use]
    pub fn parse_drops(&self) -> Vec<ParseDropSummary> {
        let mut rows: Vec<ParseDropSummary> = match self.parse_drops.read() {
            Ok(guard) => guard.values().cloned().collect(),
            Err(poisoned) => poisoned.into_inner().values().cloned().collect(),
        };
        rows.sort_by(|left, right| {
            right
                .last_seen_at
                .cmp(&left.last_seen_at)
                .then_with(|| left.source.cmp(&right.source))
                .then_with(|| left.stage.cmp(&right.stage))
                .then_with(|| left.reason.cmp(&right.reason))
        });
        rows
    }

    fn remember_parse_drop(&self, at: Timestamp, diagnosis: &ParseDropDiagnosis) {
        let count = *diagnosis.dropped.as_u32();
        if count == 0_u32 {
            return;
        }
        let key = (diagnosis.source, diagnosis.stage, diagnosis.reason);
        let mut guard = match self.parse_drops.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(existing) = guard.get_mut(&key) {
            existing.dropped_count = existing.dropped_count.saturating_add(count);
            existing.last_seen_at = at;
            diagnosis.detail.as_str().clone_into(&mut existing.detail);
            return;
        }
        if guard.len() >= PARSE_DROP_LIMIT
            && let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(candidate_key, summary)| (summary.last_seen_at, *candidate_key))
                .map(|(candidate_key, _)| *candidate_key)
        {
            let _evicted = guard.remove(&oldest_key);
        }
        let _inserted = guard.insert(
            key,
            ParseDropSummary {
                source: diagnosis.source,
                stage: diagnosis.stage,
                reason: diagnosis.reason,
                dropped_count: count,
                last_seen_at: at,
                detail: diagnosis.detail.as_str().to_owned(),
            },
        );
    }

    #[must_use]
    pub fn portfolio_failure(&self) -> Option<SyncFailureReason> {
        match self.portfolio.read() {
            Ok(guard) => *guard,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }

    fn remember(&self, diagnosis: &SyncDiagnosis) {
        let reason = match (diagnosis.job, diagnosis.result) {
            (SyncJob::Portfolio, SyncResult::Complete | SyncResult::Partial) => None,
            (SyncJob::Portfolio, SyncResult::Failed) => {
                Some(sync_failure_reason(&diagnosis.errors))
            }
            (SyncJob::Portfolio, SyncResult::AccessBlocked) => {
                Some(SyncFailureReason::AccessDenied)
            }
            (
                SyncJob::Transactions
                | SyncJob::TransactionsFullInspection
                | SyncJob::InstrumentMaster,
                _,
            ) => return,
        };
        match self.portfolio.write() {
            Ok(mut guard) => *guard = reason,
            Err(poisoned) => *poisoned.into_inner() = reason,
        }
    }
}

impl Drop for DiagnosticsLog {
    fn drop(&mut self) {
        self.lines = None;
        if let Some(writer) = self.writer.take() {
            let _joined = writer.join();
        }
    }
}

impl DiagnosticsSink for DiagnosticsLog {
    fn record(&self, event: &DiagnosticEvent) {
        let now = self.clock.now();
        match event {
            DiagnosticEvent::Sync(diagnosis) => self.remember(diagnosis),
            DiagnosticEvent::ParseDrop(diagnosis) => self.remember_parse_drop(now, diagnosis),
            DiagnosticEvent::BrokerCall(_)
            | DiagnosticEvent::ResponseRejected { .. }
            | DiagnosticEvent::TokenIssue(_)
            | DiagnosticEvent::AiCommandApplied { .. }
            | DiagnosticEvent::Job(_)
            | DiagnosticEvent::Feed(_)
            | DiagnosticEvent::SourceCall(_)
            | DiagnosticEvent::SourceRejected { .. }
            | DiagnosticEvent::Relinked { .. }
            | DiagnosticEvent::ToolRead(_)
            | DiagnosticEvent::SettingsRewriteFailed(_)
            | DiagnosticEvent::WakeTriggerFailed(_)
            | DiagnosticEvent::WakeArrivalsDropped(_)
            | DiagnosticEvent::ChatTurnFailed(_) => {}
        }
        let (routing, summary) = match self.calls.write() {
            Ok(mut tally) => tally.observe(now, event),
            Err(poisoned) => poisoned.into_inner().observe(now, event),
        };
        let Some(lines) = &self.lines else {
            return;
        };
        if let Some(line) = summary {
            let _queued = lines.send(line);
        }
        if routing == CallRouting::WriteNow {
            let _queued = lines.send(format_line(now, event));
        }
    }
}

fn write_lines(directory: &Path, received: &Receiver<String>) {
    while let Ok(line) = received.recv() {
        let _written = append_line(directory, &line, LOG_LIMIT);
    }
}

pub fn append_line(directory: &Path, line: &str, limit: u64) -> std::io::Result<()> {
    std::fs::create_dir_all(directory)?;
    let path = directory.join(LOG_FILE);
    let length = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
    if length >= limit {
        std::fs::rename(&path, directory.join(ROTATED_FILE))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    file.write_all(format!("{line}\n").as_bytes())
}

#[must_use]
pub fn format_line(at: Timestamp, event: &DiagnosticEvent) -> String {
    let stamp = kst_iso(at).unwrap_or_else(|| String::from("unknown-time"));
    format!("{stamp} {}", describe(event))
}

fn describe(event: &DiagnosticEvent) -> String {
    match event {
        DiagnosticEvent::BrokerCall(call) => describe_call(call),
        DiagnosticEvent::ResponseRejected {
            endpoint,
            mismatch,
            detail,
        } => format!(
            "toss-response endpoint={endpoint:?} mismatch={mismatch:?} detail=\"{}\"",
            detail.as_str()
        ),
        DiagnosticEvent::TokenIssue(issue) => describe_token(issue),
        DiagnosticEvent::Sync(diagnosis) => describe_sync(diagnosis),
        DiagnosticEvent::AiCommandApplied { tool, summary } => format!(
            "ai-command tool={} summary=\"{}\"",
            tool.as_str(),
            summary.as_str()
        ),
        DiagnosticEvent::Feed(diagnosis) => describe_feed(diagnosis),
        DiagnosticEvent::SourceCall(call) => describe_source_call(call),
        DiagnosticEvent::Relinked { instruments, items } => format!(
            "news-relink instruments={} items={}",
            instruments.as_u32(),
            items.as_u32()
        ),
        DiagnosticEvent::SourceRejected { source, detail } => format!(
            "source-rejected source={source:?} detail=\"{}\"",
            detail.as_str()
        ),
        DiagnosticEvent::Job(diagnosis) => describe_job(diagnosis),
        DiagnosticEvent::ToolRead(diagnosis) => describe_tool_read(diagnosis),
        DiagnosticEvent::SettingsRewriteFailed(failure) => {
            format!("ai-settings-rewrite failed={failure:?}")
        }
        DiagnosticEvent::WakeTriggerFailed(failure) => {
            format!("wake-trigger failed={failure:?}")
        }
        DiagnosticEvent::WakeArrivalsDropped(count) => {
            format!("wake-trigger dropped={}", count.as_u32())
        }
        DiagnosticEvent::ChatTurnFailed(diagnosis) => describe_chat_turn(diagnosis),
        DiagnosticEvent::ParseDrop(diagnosis) => describe_parse_drop(diagnosis),
    }
}

const fn parse_drop_stage_name(stage: ParseDropStage) -> &'static str {
    match stage {
        ParseDropStage::DartFundamentals => "dart-fundamentals",
        ParseDropStage::SecFundamentals => "sec-fundamentals",
        ParseDropStage::QuantInputs => "quant-inputs",
        ParseDropStage::ResearchInputs => "research-inputs",
        ParseDropStage::Disclosures => "disclosures",
        ParseDropStage::News => "news",
        ParseDropStage::MarketCandles => "market-candles",
        ParseDropStage::Orders => "order-history",
        ParseDropStage::AiOutputVerification => "ai-output-verification",
    }
}

const fn parse_drop_reason_name(reason: ParseDropReason) -> &'static str {
    match reason {
        ParseDropReason::UnmappedAccountLabel => "unmapped-account-label",
        ParseDropReason::UnparseableAmount => "unparseable-amount",
        ParseDropReason::CurrencyOrPeriodMismatch => "currency-or-period-mismatch",
        ParseDropReason::InvalidRowTimestamp => "invalid-row-timestamp",
        ParseDropReason::UnlinkedIssuer => "unlinked-issuer",
        ParseDropReason::MissingRequiredField => "missing-required-field",
        ParseDropReason::ClaimVerificationRejected => "claim-verification-rejected",
        ParseDropReason::PartialBatchDropped => "partial-batch-dropped",
    }
}

pub(crate) const fn parse_drop_source_code(source: ParseDropSource) -> &'static str {
    match source {
        ParseDropSource::DataSource(data_source) => {
            crate::ipc::self_check::source_code(data_source)
        }
        ParseDropSource::TossBroker => "toss-broker",
        ParseDropSource::AiAnalysis => "ai-analysis",
    }
}

fn describe_parse_drop(diagnosis: &ParseDropDiagnosis) -> String {
    format!(
        "parse_drop source={} stage={} reason={} dropped={} kept={} detail=\"{}\"",
        parse_drop_source_code(diagnosis.source),
        parse_drop_stage_name(diagnosis.stage),
        parse_drop_reason_name(diagnosis.reason),
        diagnosis.dropped.as_u32(),
        diagnosis.kept.as_u32(),
        diagnosis.detail.as_str()
    )
}

fn stream_kind_name(kind: StreamFailureKind) -> String {
    let fixed = match kind {
        StreamFailureKind::LineTooLong => "line-too-long",
        StreamFailureKind::MalformedJson => "malformed-json",
        StreamFailureKind::EmptyLine => "empty-line",
        StreamFailureKind::UnexpectedShape => "unexpected-shape",
        StreamFailureKind::FieldTooLong => "field-too-long",
        StreamFailureKind::InvalidValue => "invalid-value",
        StreamFailureKind::OutOfOrder => "out-of-order",
        StreamFailureKind::IsolationRegressed => "isolation-regressed",
        StreamFailureKind::PreflightMismatch => "preflight-mismatch",
        StreamFailureKind::MissingReply => "missing-reply",
        StreamFailureKind::IdleTimeout => "idle-timeout",
        StreamFailureKind::Disconnected => "disconnected",
        StreamFailureKind::TurnFailed(_) | StreamFailureKind::ProcessEnded(_) => {
            return crate::platform::briefing_failure::stream_code(kind).replace('_', "-");
        }
    };
    String::from(fixed)
}

fn describe_chat_turn(diagnosis: &ChatFailureDiagnosis) -> String {
    let mut line = format!("chat-turn result=failed reason={:?}", diagnosis.reason);
    if let Some(stream) = diagnosis.stream {
        let _kind = write!(line, " stream={}", stream_kind_name(stream.kind()));
        if let Some(bytes) = stream.line_bytes() {
            let _bytes = write!(line, " line_bytes={}", bytes.as_usize());
        }
    }
    if let Some(tool) = &diagnosis.last_tool {
        let _tool = write!(line, " last_tool=\"{}\"", tool.as_str());
    }
    line
}

const fn tool_name(tool: MarketToolName) -> &'static str {
    match tool {
        MarketToolName::Quote => "get_quote",
        MarketToolName::Candles => "get_candles",
        MarketToolName::Overview => "get_market_overview",
        MarketToolName::Rankings => "get_rankings",
        MarketToolName::Sectors => "get_sectors",
        MarketToolName::InvestorFlow => "get_investor_flow",
    }
}

fn describe_tool_read(diagnosis: &ToolReadDiagnosis) -> String {
    let tool = tool_name(diagnosis.tool);
    match diagnosis.result {
        ToolReadResult::NotConnected => format!("tool-read tool={tool} result=not-connected"),
        ToolReadResult::Failed(error) => format!(
            "tool-read tool={tool} result=failed endpoint={:?} status={:?} kind={:?}",
            error.endpoint(),
            error.status(),
            error.kind()
        ),
    }
}

fn describe_job(diagnosis: &JobDiagnosis) -> String {
    let job = diagnosis.job.as_str();
    match &diagnosis.note {
        JobRunNote::Executed { summary, processed } => format!(
            "job id={job} result=executed summary={} processed={}",
            summary.as_str(),
            processed.as_u32()
        ),
        JobRunNote::ExecutedOnRetry { summary, processed } => format!(
            "job id={job} result=executed summary={} processed={} attempt=2",
            summary.as_str(),
            processed.as_u32()
        ),
        JobRunNote::SkippedMissedWindow => format!("job id={job} result=skipped-missed-window"),
        JobRunNote::Deferred => format!("job id={job} result=deferred"),
        JobRunNote::Failed(reason) => {
            format!("job id={job} result=failed reason={}", reason.as_str())
        }
    }
}

const fn feed_result_name(result: FeedRunResult) -> &'static str {
    match result {
        FeedRunResult::Collected => "collected",
        FeedRunResult::NoData => "no-new-items",
        FeedRunResult::NotConfigured => "not-configured",
        FeedRunResult::Failed(FeedFailure::Unavailable) => "failed-unavailable",
        FeedRunResult::Failed(FeedFailure::InvalidResponse) => "failed-invalid-response",
        FeedRunResult::Failed(FeedFailure::InvalidCredential) => "failed-credential",
        FeedRunResult::Failed(FeedFailure::Storage) => "failed-storage",
    }
}

fn describe_feed(diagnosis: &FeedDiagnosis) -> String {
    format!(
        "news-feed source={:?} result={} fetched={} duplicates={} known={} stored={} linked={} name_seen={} matched={} needs_context={} group_only={} boundary={}",
        diagnosis.source,
        feed_result_name(diagnosis.result),
        diagnosis.fetched.as_u32(),
        diagnosis.duplicates.as_u32(),
        diagnosis.known.as_u32(),
        diagnosis.stored.as_u32(),
        diagnosis.linked.as_u32(),
        diagnosis.probe.name_seen.as_u32(),
        diagnosis.probe.matched.as_u32(),
        diagnosis.probe.needs_context.as_u32(),
        diagnosis.probe.group_only.as_u32(),
        diagnosis.probe.boundary.as_u32()
    )
}

fn describe_source_call(call: &SourceCall) -> String {
    let mut line = format!(
        "source-call source={:?} host={}",
        call.source,
        call.host.as_str()
    );
    write_result(&mut line, call.result);
    if let Some(duration) = call.duration.and_then(millis) {
        let _duration = write!(line, " ms={duration}");
    }
    line
}

fn write_result(line: &mut String, result: CallResult) {
    let _result = match result {
        CallResult::Status(status) => write!(line, " status={}", status.as_u16()),
        CallResult::Transport(failure) => write!(line, " transport={}", transport_name(failure)),
        CallResult::StatusWithQuota(status, quota) => {
            let _status = write!(line, " status={}", status.as_u16());
            write_quota(line, &quota)
        }
        CallResult::Paused(hold) => {
            write!(line, " circuit=open hold_s={}", hold.as_parts().0.as_u64())
        }
        CallResult::Resumed(skipped) => {
            write!(line, " circuit=closed skipped={}", skipped.as_u32())
        }
    };
}

fn write_quota(line: &mut String, quota: &RateQuota) -> std::fmt::Result {
    for (name, value) in [
        ("limit", quota.limit),
        ("remaining", quota.remaining),
        ("reset", quota.reset),
        ("retry_after", quota.retry_after),
    ] {
        if let Some(count) = value {
            write!(line, " {name}={}", count.as_u64())?;
        }
    }
    Ok(())
}

fn describe_call(call: &BrokerCall) -> String {
    let method = match call.method {
        CallMethod::Get => "GET",
        CallMethod::Post => "POST",
    };
    let mut line = format!("toss-call {method} {}", call.path.as_str());
    write_result(&mut line, call.result);
    if let Some(code) = &call.code {
        let _code = write!(line, " code={}", code.as_str());
    }
    if let Some(request) = &call.request {
        let _request = write!(line, " request={}", request.as_str());
    }
    if let Some(duration) = call.duration.and_then(millis) {
        let _duration = write!(line, " ms={duration}");
    }
    line
}

const fn transport_name(failure: TransportFailure) -> &'static str {
    match failure {
        TransportFailure::Timeout => "timeout",
        TransportFailure::Connect => "connect",
        TransportFailure::Dns => "dns",
        TransportFailure::Refused => "tcp-refused",
        TransportFailure::Reset => "tcp-reset",
        TransportFailure::Tls => "tls",
        TransportFailure::Blocked => "blocked-locally",
        TransportFailure::Body => "body",
        TransportFailure::TooLarge => "too-large",
        TransportFailure::Other => "other",
    }
}

fn millis(span: TimeSpan) -> Option<u64> {
    let (seconds, nanos) = span.as_parts();
    seconds
        .as_u64()
        .checked_mul(1_000)?
        .checked_add(u64::from(nanos.as_u32().checked_div(1_000_000)?))
}

fn describe_token(issue: &TokenIssue) -> String {
    match issue {
        TokenIssue::Issued => String::from("toss-token result=issued"),
        TokenIssue::MissingCredentials => String::from("toss-token result=missing-keys"),
        TokenIssue::Keychain => String::from("toss-token result=keychain-failed"),
        TokenIssue::Rejected(kind) => format!("toss-token result=rejected kind={kind:?}"),
        TokenIssue::InvalidResponse(detail) => format!(
            "toss-token result=invalid-response detail=\"{}\"",
            detail.as_str()
        ),
        TokenIssue::Transport => String::from("toss-token result=transport-failed"),
        TokenIssue::Renewal => String::from("toss-token result=renewal-failed"),
    }
}

fn describe_sync(diagnosis: &SyncDiagnosis) -> String {
    let job = match diagnosis.job {
        SyncJob::Portfolio => "portfolio",
        SyncJob::Transactions => "transactions",
        SyncJob::TransactionsFullInspection => "transactions-full-inspection",
        SyncJob::InstrumentMaster => "instrument-master",
    };
    let result = match diagnosis.result {
        SyncResult::Complete => "complete",
        SyncResult::Partial => "partial",
        SyncResult::Failed => "failed",
        SyncResult::AccessBlocked => "access-blocked",
    };
    let errors: Vec<String> = diagnosis
        .errors
        .iter()
        .map(|error| format!("{:?}:{:?}", error.endpoint(), error.kind()))
        .collect();
    if errors.is_empty() {
        format!("sync job={job} result={result}")
    } else {
        format!(
            "sync job={job} result={result} errors=[{}]",
            errors.join(", ")
        )
    }
}

#[cfg(test)]
mod run_end_tests;
#[cfg(test)]
mod tests;
