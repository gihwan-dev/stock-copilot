use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::future::Future;

use domain::Timestamp;

use crate::Clock;
use crate::collect_records::{AccountLabel, CollectRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkTarget {
    Data,
    Test,
}

impl fmt::Display for SinkTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Data => "data",
            Self::Test => "test",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SinkTable {
    CurrentHoldings,
    HoldingSnapshots,
    AccountSummaries,
    Transactions,
    Disclosures,
    News,
    DailyPrices,
    RunLog,
}

impl SinkTable {
    pub const ALL: [Self; 8] = [
        Self::CurrentHoldings,
        Self::HoldingSnapshots,
        Self::AccountSummaries,
        Self::Transactions,
        Self::Disclosures,
        Self::News,
        Self::DailyPrices,
        Self::RunLog,
    ];

    pub const LOADED: [Self; 7] = [
        Self::CurrentHoldings,
        Self::HoldingSnapshots,
        Self::AccountSummaries,
        Self::Transactions,
        Self::Disclosures,
        Self::News,
        Self::DailyPrices,
    ];

    #[must_use]
    pub const fn write_mode(self) -> TableWriteMode {
        match self {
            Self::CurrentHoldings => TableWriteMode::Overwrite,
            Self::AccountSummaries => TableWriteMode::UpdateByKey,
            Self::HoldingSnapshots
            | Self::Transactions
            | Self::Disclosures
            | Self::News
            | Self::DailyPrices
            | Self::RunLog => TableWriteMode::AppendOnly,
        }
    }
}

impl fmt::Display for SinkTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::CurrentHoldings => "현재 보유",
            Self::HoldingSnapshots => "보유 스냅샷",
            Self::AccountSummaries => "계좌 요약",
            Self::Transactions => "거래 내역",
            Self::Disclosures => "공시",
            Self::News => "뉴스",
            Self::DailyPrices => "일별 시세",
            Self::RunLog => "실행 기록",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableWriteMode {
    AppendOnly,
    UpdateByKey,
    Overwrite,
}

impl CollectRecord {
    #[must_use]
    pub const fn table(&self) -> SinkTable {
        match self {
            Self::CurrentHoldings(_) => SinkTable::CurrentHoldings,
            Self::HoldingSnapshot(_) => SinkTable::HoldingSnapshots,
            Self::AccountSummary(_) => SinkTable::AccountSummaries,
            Self::Transaction(_) | Self::TransactionCancel(_) => SinkTable::Transactions,
            Self::Disclosure(_) => SinkTable::Disclosures,
            Self::News(_) => SinkTable::News,
            Self::DailyPrice(_) => SinkTable::DailyPrices,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchError {
    DuplicateCurrentHoldings,
}

impl fmt::Display for BatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DuplicateCurrentHoldings => {
                "같은 계좌의 current_holdings 레코드가 두 번 이상 있습니다."
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectBatch(Vec<CollectRecord>);

impl CollectBatch {
    pub fn try_new(records: Vec<CollectRecord>) -> Result<Self, BatchError> {
        let mut accounts: BTreeSet<&AccountLabel> = BTreeSet::new();
        for record in &records {
            if let CollectRecord::CurrentHoldings(holdings) = record
                && !accounts.insert(&holdings.account)
            {
                return Err(BatchError::DuplicateCurrentHoldings);
            }
        }
        Ok(Self(records))
    }

    #[must_use]
    pub fn as_records(&self) -> &[CollectRecord] {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct RowCount(usize);

impl RowCount {
    #[must_use]
    pub const fn new(value: usize) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_usize(&self) -> &usize {
        &self.0
    }

    #[must_use]
    pub const fn plus_one(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    #[must_use]
    pub const fn plus(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl fmt::Display for RowCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TableCounts {
    pub added: RowCount,
    pub updated: RowCount,
    pub skipped: RowCount,
    pub failed: RowCount,
    pub archived: RowCount,
    pub deduplicated: RowCount,
}

impl TableCounts {
    #[must_use]
    pub const fn plus(self, other: Self) -> Self {
        Self {
            added: self.added.plus(other.added),
            updated: self.updated.plus(other.updated),
            skipped: self.skipped.plus(other.skipped),
            failed: self.failed.plus(other.failed),
            archived: self.archived.plus(other.archived),
            deduplicated: self.deduplicated.plus(other.deduplicated),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableLoad {
    pub table: SinkTable,
    pub counts: TableCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LoadReport {
    pub tables: Vec<TableLoad>,
}

impl LoadReport {
    #[must_use]
    pub fn totals(&self) -> TableCounts {
        self.tables
            .iter()
            .fold(TableCounts::default(), |sum, row| sum.plus(row.counts))
    }

    #[must_use]
    pub fn outcome(&self) -> RunOutcome {
        if self.totals().failed == RowCount::new(0) {
            RunOutcome::Succeeded
        } else {
            RunOutcome::PartiallyFailed
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedTables {
    pub created: RowCount,
    pub existing: RowCount,
    pub renamed: RowCount,
    pub added: RowCount,
    pub unrenamed: BTreeMap<SinkTable, SinkFailure>,
    pub unadded: BTreeMap<SinkTable, SinkFailure>,
    pub unchecked: BTreeMap<SinkTable, SinkFailure>,
    pub uncreated: BTreeMap<SinkTable, SinkFailure>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkFailure {
    Unauthorized,
    ParentNotFound,
    TablesMissing,
    RateLimited,
    ServiceTrouble,
    Unreachable,
    Rejected,
    InvalidResponse,
    DuplicateTables,
    InvalidRecord,
    ColumnTypeMismatch,
}

impl fmt::Display for SinkFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unauthorized => {
                "노션이 인증을 거부했습니다. 노션 통합 키와 페이지 연결을 확인하세요."
            }
            Self::ParentNotFound => {
                "설정한 상위 페이지를 찾지 못했습니다. 페이지 ID와 통합 연결을 확인하세요."
            }
            Self::TablesMissing => {
                "적재할 노션 DB가 없습니다. 먼저 `stock-collect notion-init`을 실행하세요."
            }
            Self::RateLimited => "노션 요청 한도(429)가 재시도 한도 뒤에도 풀리지 않았습니다.",
            Self::ServiceTrouble => "노션 서버 오류(5xx)가 재시도 한도 뒤에도 계속됐습니다.",
            Self::Unreachable => "노션 서버에 연결하지 못했습니다.",
            Self::Rejected => "노션이 요청을 거절했습니다.",
            Self::InvalidResponse => "노션 응답을 해석하지 못했습니다.",
            Self::DuplicateTables => {
                "같은 제목의 노션 DB가 둘 이상 있습니다. 하나만 남기고 다시 실행하세요."
            }
            Self::InvalidRecord => "기록 값을 노션 속성으로 바꾸지 못했습니다.",
            Self::ColumnTypeMismatch => {
                "이름은 같지만 종류(숫자·선택·날짜 등)가 다른 열이 있습니다. 그 열의 종류를 맞추거나 이름을 바꾼 뒤 다시 실행하세요."
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOutcome {
    Succeeded,
    PartiallyFailed,
    Failed,
}

impl fmt::Display for RunOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Succeeded => "성공",
            Self::PartiallyFailed => "일부 실패",
            Self::Failed => "실패",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    pub at: Timestamp,
    pub target: SinkTarget,
    pub outcome: RunOutcome,
    pub report: LoadReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunLogged;

pub trait CollectSink: Send + Sync {
    fn prepare_tables(
        &self,
        target: SinkTarget,
    ) -> impl Future<Output = Result<PreparedTables, SinkFailure>> + Send;
    fn load_records(
        &self,
        target: SinkTarget,
        batch: &CollectBatch,
    ) -> impl Future<Output = Result<LoadReport, SinkFailure>> + Send;
    fn record_run(
        &self,
        target: SinkTarget,
        run: &RunRecord,
    ) -> impl Future<Output = Result<RunLogged, SinkFailure>> + Send;
    fn mistyped_tables(
        &self,
        _target: SinkTarget,
    ) -> impl Future<Output = BTreeSet<SinkTable>> + Send {
        std::future::ready(BTreeSet::new())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadOutcome {
    pub load: Result<LoadReport, SinkFailure>,
    pub run_log: Result<RunLogged, SinkFailure>,
    pub mistyped: BTreeSet<SinkTable>,
}

pub async fn load_collected<S: CollectSink, C: Clock + ?Sized>(
    sink: &S,
    clock: &C,
    target: SinkTarget,
    batch: &CollectBatch,
) -> LoadOutcome {
    let load = sink.load_records(target, batch).await;
    let (outcome, report) = match &load {
        Ok(report) => (report.outcome(), report.clone()),
        Err(_failure) => (RunOutcome::Failed, LoadReport::default()),
    };
    let run = RunRecord {
        at: clock.now(),
        target,
        outcome,
        report,
    };
    let run_log = sink.record_run(target, &run).await;
    let mistyped = sink.mistyped_tables(target).await;
    LoadOutcome {
        load,
        run_log,
        mistyped,
    }
}
