use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use tokio::sync::Mutex;

use application::{
    CollectBatch, CollectRecord, CollectSink, LoadReport, PreparedTables, RowCount, RunLogged,
    RunRecord, SinkFailure, SinkTable, SinkTarget, TableCounts, TableLoad,
};

use crate::endpoint::NotionEndpoint;
use crate::http::{BuildError, NotionHttp, NotionToken};
use crate::load::{Columns, load_table};
use crate::pace::{PaceClock, RequestPacer};
use crate::pages::{create_row, deduplicate, existing};
use crate::run_log::run_row;
use crate::tables::{create_table, data_source, directory, rename_columns};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotionPageId(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageIdError {
    Invalid,
}

impl NotionPageId {
    pub fn parse(text: &str) -> Result<Self, PageIdError> {
        let compact: String = text
            .trim()
            .chars()
            .filter(|letter| *letter != '-')
            .collect();
        if compact.len() == 32 && compact.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Ok(Self(compact.to_ascii_lowercase()))
        } else {
            Err(PageIdError::Invalid)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotionPages {
    data: NotionPageId,
    test: NotionPageId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PagesError {
    SamePage,
}

impl NotionPages {
    pub fn try_new(data: NotionPageId, test: NotionPageId) -> Result<Self, PagesError> {
        if data == test {
            return Err(PagesError::SamePage);
        }
        Ok(Self { data, test })
    }

    const fn page(&self, target: SinkTarget) -> &NotionPageId {
        match target {
            SinkTarget::Data => &self.data,
            SinkTarget::Test => &self.test,
        }
    }
}

#[derive(Debug, Default)]
struct CheckedTables {
    data: BTreeSet<SinkTable>,
    test: BTreeSet<SinkTable>,
}

impl CheckedTables {
    const fn of(&mut self, target: SinkTarget) -> &mut BTreeSet<SinkTable> {
        match target {
            SinkTarget::Data => &mut self.data,
            SinkTarget::Test => &mut self.test,
        }
    }
}

pub struct NotionSink {
    http: NotionHttp,
    pages: NotionPages,
    checked: Mutex<CheckedTables>,
}

impl fmt::Debug for NotionSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NotionSink(<redacted>)")
    }
}

impl NotionSink {
    pub fn new(
        endpoint: &NotionEndpoint,
        token: &NotionToken,
        pages: NotionPages,
        clock: Arc<dyn PaceClock>,
    ) -> Result<Self, BuildError> {
        Ok(Self {
            http: NotionHttp::new(endpoint, token, RequestPacer::new(clock))?,
            pages,
            checked: Mutex::new(CheckedTables::default()),
        })
    }

    const fn page(&self, target: SinkTarget) -> &NotionPageId {
        self.pages.page(target)
    }

    async fn mark_checked(&self, target: SinkTarget, table: SinkTable) {
        self.checked.lock().await.of(target).insert(table);
    }

    async fn columns(&self, target: SinkTarget, table: SinkTable) -> Columns {
        if self.checked.lock().await.of(target).contains(&table) {
            Columns::Checked
        } else {
            Columns::Unchecked
        }
    }
}

impl CollectSink for NotionSink {
    async fn prepare_tables(&self, target: SinkTarget) -> Result<PreparedTables, SinkFailure> {
        let page = self.page(target);
        let directory = directory(&self.http, page).await?;
        let mut created = RowCount::default();
        let mut renamed = RowCount::default();
        for table in SinkTable::ALL {
            if let Some(database_id) = directory.get(&table) {
                renamed = renamed.plus(rename_columns(&self.http, table, database_id).await?);
            } else {
                create_table(&self.http, page, table).await?;
                created = created.plus_one();
            }
            self.mark_checked(target, table).await;
        }
        Ok(PreparedTables {
            created,
            existing: RowCount::new(directory.len()),
            renamed,
        })
    }

    async fn load_records(
        &self,
        target: SinkTarget,
        batch: &CollectBatch,
    ) -> Result<LoadReport, SinkFailure> {
        let directory = directory(&self.http, self.page(target)).await?;
        let needed: BTreeSet<SinkTable> = batch
            .as_records()
            .iter()
            .map(CollectRecord::table)
            .collect();
        let tables = SinkTable::LOADED
            .into_iter()
            .filter(|table| needed.contains(table))
            .map(|table| {
                directory
                    .get(&table)
                    .map(|database_id| (table, database_id))
                    .ok_or(SinkFailure::TablesMissing)
            })
            .collect::<Result<Vec<(SinkTable, &String)>, SinkFailure>>()?;
        let mut report = LoadReport::default();
        for (table, database_id) in tables {
            let columns = self.columns(target, table).await;
            let counts = load_table(&self.http, (table, database_id), batch, columns).await;
            report.tables.push(TableLoad { table, counts });
        }
        Ok(report)
    }

    async fn record_run(
        &self,
        target: SinkTarget,
        run: &RunRecord,
    ) -> Result<RunLogged, SinkFailure> {
        let row = run_row(run).map_err(|_error| SinkFailure::InvalidRecord)?;
        let directory = directory(&self.http, self.page(target)).await?;
        let database_id = directory
            .get(&SinkTable::RunLog)
            .ok_or(SinkFailure::TablesMissing)?;
        let source = data_source(&self.http, database_id).await?;
        let found = existing(&self.http, &source).await?;
        let unique = deduplicate(&self.http, found, &mut TableCounts::default()).await;
        if unique.contains_key(&row.key) {
            return Ok(RunLogged);
        }
        create_row(&self.http, &source, &row)
            .await
            .map(|_page| RunLogged)
    }
}
