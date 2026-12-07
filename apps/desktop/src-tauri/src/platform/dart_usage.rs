use application::{
    Clock, DART_DAILY_CALL_LIMIT, DartCallCount, DartDailyUsage, DiagnosticEvent, DiagnosticsSink,
};
use domain::{CalendarDate, DataSource, OffsetSeconds};
use std::fmt::{self, Debug, Formatter};
use std::sync::{Arc, RwLock};

#[cfg(test)]
mod tests;

const KST_OFFSET_SECONDS: i32 = 32_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DayCount {
    day: CalendarDate,
    calls: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DartQuota {
    Counted,
    Free,
}

const fn quota_of(source: DataSource) -> DartQuota {
    match source {
        DataSource::DartDisclosureApi | DataSource::DartFundamentals => DartQuota::Counted,
        DataSource::KindDisclosure
        | DataSource::DartDisclosureRss
        | DataSource::KindCorpList
        | DataSource::Hankyung
        | DataSource::Maekyung
        | DataSource::Yonhap
        | DataSource::Edaily
        | DataSource::SegyeFinance
        | DataSource::GoogleNews
        | DataSource::WebSearch
        | DataSource::YahooFinance
        | DataSource::SecEdgar
        | DataSource::BankOfKorea
        | DataSource::FederalReserve
        | DataSource::UsTreasury
        | DataSource::Fred => DartQuota::Free,
    }
}

pub struct DartUsageMeter {
    clock: Arc<dyn Clock>,
    next: Arc<dyn DiagnosticsSink>,
    count: RwLock<Option<DayCount>>,
}

impl Debug for DartUsageMeter {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("DartUsageMeter").finish_non_exhaustive()
    }
}

impl DartUsageMeter {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>, next: Arc<dyn DiagnosticsSink>) -> Self {
        Self {
            clock,
            next,
            count: RwLock::new(None),
        }
    }

    fn today(&self) -> Option<CalendarDate> {
        self.clock
            .now()
            .date_at_offset(OffsetSeconds::new(KST_OFFSET_SECONDS))
            .ok()
    }

    fn bump(&self) {
        let mut count = match self.count.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let Some(day) = self.today() else {
            return;
        };
        let calls = match *count {
            Some(current) if current.day == day => current.calls.saturating_add(1),
            Some(_) | None => 1,
        };
        *count = Some(DayCount { day, calls });
    }

    #[must_use]
    pub fn usage(&self) -> DartDailyUsage {
        let today = self.today();
        let count = match self.count.read() {
            Ok(guard) => *guard,
            Err(poisoned) => *poisoned.into_inner(),
        };
        let used = match (count, today) {
            (Some(current), Some(day)) if current.day == day => current.calls,
            (Some(_) | None, _) => 0,
        };
        DartDailyUsage::new(DartCallCount::new(used), DART_DAILY_CALL_LIMIT)
    }
}

impl DiagnosticsSink for DartUsageMeter {
    fn record(&self, event: &DiagnosticEvent) {
        if let DiagnosticEvent::SourceCall(call) = event
            && quota_of(call.source) == DartQuota::Counted
        {
            self.bump();
        }
        self.next.record(event);
    }
}
