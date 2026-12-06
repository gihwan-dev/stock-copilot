use super::DartUsageMeter;
use application::{
    CallResult, Clock, DART_DAILY_CALL_LIMIT, DartCallCount, DartDailyUsage, DiagnosticEvent,
    DiagnosticText, DiagnosticsSink, HttpStatusCode, SourceCall,
};
use domain::{DataSource, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, RwLock};

struct MovableClock(AtomicI64);

impl Clock for MovableClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(self.0.load(Ordering::SeqCst)),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }
}

#[derive(Default)]
struct Forwarded(RwLock<Vec<DiagnosticEvent>>);

struct ForwardTo(Arc<Forwarded>);

impl DiagnosticsSink for ForwardTo {
    fn record(&self, event: &DiagnosticEvent) {
        if let Ok(mut seen) = self.0.0.write() {
            seen.push(event.clone());
        }
    }
}

fn call(source: DataSource) -> DiagnosticEvent {
    DiagnosticEvent::SourceCall(SourceCall {
        source,
        host: DiagnosticText::new("opendart.fss.or.kr"),
        result: CallResult::Status(HttpStatusCode::new(200)),
        duration: None,
    })
}

const KST_DAY_END_UTC: i64 = 1_796_828_399;

#[test]
fn dart_calls_count_toward_today_and_reset_at_kst_midnight() {
    let clock = Arc::new(MovableClock(AtomicI64::new(KST_DAY_END_UTC - 600)));
    let forwarded = Arc::new(Forwarded::default());
    let meter = DartUsageMeter::new(
        Arc::<MovableClock>::clone(&clock),
        Arc::new(ForwardTo(Arc::clone(&forwarded))),
    );
    assert_eq!(
        meter.usage(),
        DartDailyUsage::new(DartCallCount::new(0), DART_DAILY_CALL_LIMIT)
    );
    meter.record(&call(DataSource::DartDisclosureApi));
    meter.record(&call(DataSource::DartFundamentals));
    meter.record(&call(DataSource::DartDisclosureRss));
    meter.record(&call(DataSource::KindDisclosure));
    meter.record(&DiagnosticEvent::SourceRejected {
        source: DataSource::DartDisclosureApi,
        detail: DiagnosticText::new("거부"),
    });
    assert_eq!(
        meter.usage(),
        DartDailyUsage::new(DartCallCount::new(2), DART_DAILY_CALL_LIMIT)
    );
    assert_eq!(forwarded.0.read().expect("잠금").len(), 5);
    clock.0.store(KST_DAY_END_UTC + 1, Ordering::SeqCst);
    assert_eq!(
        meter.usage(),
        DartDailyUsage::new(DartCallCount::new(0), DART_DAILY_CALL_LIMIT)
    );
    meter.record(&call(DataSource::DartDisclosureApi));
    assert_eq!(
        meter.usage(),
        DartDailyUsage::new(DartCallCount::new(1), DART_DAILY_CALL_LIMIT)
    );
}
