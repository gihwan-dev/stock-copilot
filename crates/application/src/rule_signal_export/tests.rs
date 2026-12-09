use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::RwLock;
use std::task::{Context, Poll, Waker};

use domain::{
    BuyRuleVerdict, CalendarDate, CalendarYear, DayNumber, ExportHorizonOutcome, KnownMarket,
    MonthNumber, Nanosecond, OffsetSeconds, OutcomeHorizon, RuleMeasurements, RuleResponseGroup,
    RuleSignalExportBundle, RuleSignalExportCount, RuleSignalExportEntry,
    RuleSignalExportEntryParts, RuleSignalExportEvidence, RuleSignalExportEvidenceParts,
    RuleSignalExportHorizon, RuleSignalKind, RuleStopState, RuleVersion, Symbol, Timestamp,
    UnixSeconds, VolumeOutcome,
};

use super::{
    ExportFilePath, ExportRuleSignals, RuleSignalExportReceipt, RuleSignalExportRepository,
    RuleSignalExportWriter,
};
use crate::{Clock, RetryDelay, SystemFailure, SystemPort, SystemPortError};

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

struct FixedClock(Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

struct StubRepository(Result<Vec<RuleSignalExportEntry>, SystemPortError>);

impl RuleSignalExportRepository for StubRepository {
    fn export_entries(
        &self,
    ) -> impl Future<Output = Result<Vec<RuleSignalExportEntry>, SystemPortError>> + Send {
        std::future::ready(self.0.clone())
    }
}

struct RecordingWriter {
    fail: Option<SystemPortError>,
    written: RwLock<Vec<RuleSignalExportBundle>>,
}

impl RuleSignalExportWriter for RecordingWriter {
    fn write_bundle(
        &self,
        bundle: &RuleSignalExportBundle,
    ) -> impl Future<Output = Result<RuleSignalExportReceipt, SystemPortError>> + Send {
        if let Some(error) = self.fail {
            return std::future::ready(Err(error));
        }
        self.written.write().expect("잠금").push(bundle.clone());
        std::future::ready(Ok(RuleSignalExportReceipt::new(
            bundle.entry_count(),
            bundle.generated_at(),
            ExportFilePath::new(PathBuf::from("/tmp/rule-signals-latest.json")),
            ExportFilePath::new(PathBuf::from("/tmp/rule-signals-2026-10-03.json")),
        )))
    }
}

fn ts(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn sample_entry(symbol: &str, raised_seconds: i64) -> RuleSignalExportEntry {
    RuleSignalExportEntry::from_parts(RuleSignalExportEntryParts {
        symbol: Symbol::try_new(symbol).expect("심볼"),
        market: KnownMarket::Kr,
        signal_kind: RuleSignalKind::B1,
        rule_version: RuleVersion::current(),
        signal_date: CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(10),
            DayNumber::new(1),
        )
        .expect("날짜"),
        raised_at: ts(raised_seconds),
        evidence: RuleSignalExportEvidence::from_parts(RuleSignalExportEvidenceParts {
            buy_verdict: BuyRuleVerdict::Met,
            checks: Vec::new(),
            volume: VolumeOutcome::Normal,
            stop_state: RuleStopState::Holding,
            measurements: RuleMeasurements::default(),
        }),
        response: RuleResponseGroup::Executed,
        outcomes: [
            RuleSignalExportHorizon::new(OutcomeHorizon::Five, ExportHorizonOutcome::Pending),
            RuleSignalExportHorizon::new(OutcomeHorizon::Twenty, ExportHorizonOutcome::Pending),
            RuleSignalExportHorizon::new(OutcomeHorizon::Sixty, ExportHorizonOutcome::Pending),
        ],
    })
}

fn storage_error() -> SystemPortError {
    SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    )
}

#[test]
fn export_rule_signals_reads_builds_bundle_and_returns_receipt() {
    let clock = FixedClock(ts(1_791_000_000));
    let later = sample_entry("005930", 1_790_836_900);
    let earlier = sample_entry("000660", 1_790_836_800);
    let repo = StubRepository(Ok(vec![later.clone(), earlier.clone()]));
    let writer = RecordingWriter {
        fail: None,
        written: RwLock::new(Vec::new()),
    };
    let receipt =
        block_on(ExportRuleSignals::new(&repo, &writer, &clock).execute()).expect("내보내기 성공");
    assert_eq!(receipt.entry_count(), RuleSignalExportCount::new(2));
    assert_eq!(*receipt.entry_count().as_usize(), 2);
    assert_eq!(receipt.exported_at(), ts(1_791_000_000));
    assert_eq!(
        receipt.latest_path().as_path(),
        PathBuf::from("/tmp/rule-signals-latest.json").as_path()
    );
    assert_eq!(
        receipt.dated_path().as_path(),
        PathBuf::from("/tmp/rule-signals-2026-10-03.json").as_path()
    );
    let written = writer.written.read().expect("잠금");
    assert_eq!(written.len(), 1);
    let bundle = written.first().expect("번들");
    assert_eq!(bundle.generated_at(), ts(1_791_000_000));
    assert_eq!(bundle.entries(), &[earlier, later]);
}

#[test]
fn export_rule_signals_propagates_repository_and_writer_errors() {
    let clock = FixedClock(ts(1_791_000_000));
    let failing_repo = StubRepository(Err(storage_error()));
    let writer = RecordingWriter {
        fail: None,
        written: RwLock::new(Vec::new()),
    };
    assert_eq!(
        block_on(ExportRuleSignals::new(&failing_repo, &writer, &clock).execute()),
        Err(storage_error())
    );
    assert!(writer.written.read().expect("잠금").is_empty());

    let ok_repo = StubRepository(Ok(Vec::new()));
    let failing_writer = RecordingWriter {
        fail: Some(storage_error()),
        written: RwLock::new(Vec::new()),
    };
    assert_eq!(
        block_on(ExportRuleSignals::new(&ok_repo, &failing_writer, &clock).execute()),
        Err(storage_error())
    );
}
