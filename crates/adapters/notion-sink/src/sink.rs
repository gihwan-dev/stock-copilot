use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use tokio::sync::Mutex;

use application::{
    CollectBatch, CollectRecord, CollectSink, LoadReport, PreparedTables, RowCount, RunLogged,
    RunRecord, SinkFailure, SinkTable, SinkTarget, TableCounts, TableLoad,
};

use crate::dashboard::{PageMade, SummaryLines, ensure_page, refresh_summary};
use crate::dashboard_views::{ViewCounts, ensure_views};
use crate::endpoint::NotionEndpoint;
use crate::http::{BuildError, NotionHttp, NotionToken};
use crate::load::{Columns, all_failed, columns_after, load_table};
use crate::pace::{PaceClock, RequestPacer};
use crate::pages::{create_row, deduplicate, existing};
use crate::run_log::run_row;
use crate::tables::{EvolveFailure, Evolved, create_table, data_source, directory, evolve_columns};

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
    data: BTreeMap<SinkTable, Columns>,
    test: BTreeMap<SinkTable, Columns>,
}

impl CheckedTables {
    const fn of(&mut self, target: SinkTarget) -> &mut BTreeMap<SinkTable, Columns> {
        match target {
            SinkTarget::Data => &mut self.data,
            SinkTarget::Test => &mut self.test,
        }
    }
}

#[derive(Debug, Default)]
struct DashboardPages {
    data: Option<String>,
    test: Option<String>,
}

impl DashboardPages {
    const fn of(&mut self, target: SinkTarget) -> &mut Option<String> {
        match target {
            SinkTarget::Data => &mut self.data,
            SinkTarget::Test => &mut self.test,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DashboardPrepared {
    pub page: Result<PageMade, SinkFailure>,
    pub views: Result<ViewCounts, SinkFailure>,
}

pub struct NotionSink {
    http: NotionHttp,
    pages: NotionPages,
    checked: Mutex<CheckedTables>,
    dashboards: Mutex<DashboardPages>,
    view_notes: Mutex<Option<Vec<String>>>,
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
            dashboards: Mutex::new(DashboardPages::default()),
            view_notes: Mutex::new(None),
        })
    }

    pub async fn prepare_dashboard(&self, target: SinkTarget) -> DashboardPrepared {
        let parent = self.page(target);
        match ensure_page(&self.http, parent).await {
            Ok((page_id, made)) => {
                let mut notes = Vec::new();
                let views = ensure_views(&self.http, parent, &page_id, &mut notes).await;
                if let Some(kept) = self.view_notes.lock().await.as_mut() {
                    kept.append(&mut notes);
                }
                *self.dashboards.lock().await.of(target) = Some(page_id);
                DashboardPrepared {
                    page: Ok(made),
                    views,
                }
            }
            Err(failure) => DashboardPrepared {
                page: Err(failure),
                views: Err(failure),
            },
        }
    }

    pub async fn keep_view_notes(&self) {
        *self.view_notes.lock().await = Some(Vec::new());
    }

    pub async fn take_view_notes(&self) -> Vec<String> {
        let mut kept = self.view_notes.lock().await;
        match kept.take() {
            Some(notes) => {
                *kept = Some(Vec::new());
                notes
            }
            None => Vec::new(),
        }
    }

    pub async fn refresh_summary(
        &self,
        target: SinkTarget,
        lines: &SummaryLines,
    ) -> Result<(), SinkFailure> {
        let page_id = self
            .dashboards
            .lock()
            .await
            .of(target)
            .clone()
            .ok_or(SinkFailure::TablesMissing)?;
        refresh_summary(&self.http, &page_id, lines).await
    }

    pub async fn record_run_noted(
        &self,
        target: SinkTarget,
        run: &RunRecord,
        note: Option<&str>,
    ) -> Result<RunLogged, SinkFailure> {
        let row = run_row(run, note).map_err(|_error| SinkFailure::InvalidRecord)?;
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

    const fn page(&self, target: SinkTarget) -> &NotionPageId {
        self.pages.page(target)
    }

    async fn mark(&self, target: SinkTarget, table: SinkTable, columns: Columns) {
        self.checked.lock().await.of(target).insert(table, columns);
    }

    async fn columns(&self, target: SinkTarget, table: SinkTable) -> Columns {
        self.checked
            .lock()
            .await
            .of(target)
            .get(&table)
            .copied()
            .unwrap_or(Columns::Unchecked)
    }
}

enum Step {
    Created(Result<(), SinkFailure>),
    Evolved(Result<Evolved, EvolveFailure>),
}

impl CollectSink for NotionSink {
    async fn prepare_tables(&self, target: SinkTarget) -> Result<PreparedTables, SinkFailure> {
        let page = self.page(target);
        let directory = directory(&self.http, page).await?;
        let mut created = RowCount::default();
        let mut renamed = RowCount::default();
        let mut added = RowCount::default();
        let mut unrenamed = BTreeMap::new();
        let mut unadded = BTreeMap::new();
        let mut unchecked = BTreeMap::new();
        let mut uncreated = BTreeMap::new();
        for table in SinkTable::ALL {
            let step = match directory.get(&table) {
                Some(database_id) => {
                    Step::Evolved(evolve_columns(&self.http, table, database_id).await)
                }
                None => Step::Created(create_table(&self.http, page, table).await),
            };
            let columns = match step {
                Step::Created(Ok(())) => {
                    created = created.plus_one();
                    Columns::Checked
                }
                Step::Evolved(Ok(count)) => {
                    renamed = renamed.plus(count.renamed);
                    added = added.plus(count.added);
                    Columns::Checked
                }
                Step::Created(Err(failure)) => {
                    uncreated.insert(table, failure);
                    Columns::Uncreated
                }
                Step::Evolved(Err(EvolveFailure::Check(failure))) => {
                    unchecked.insert(table, failure);
                    columns_after(failure).unwrap_or(Columns::Unrenamed)
                }
                Step::Evolved(Err(EvolveFailure::Rename(failure))) => {
                    unrenamed.insert(table, failure);
                    Columns::Unrenamed
                }
                Step::Evolved(Err(EvolveFailure::Add(failure))) => {
                    unadded.insert(table, failure);
                    Columns::Unrenamed
                }
            };
            self.mark(target, table, columns).await;
        }
        Ok(PreparedTables {
            created,
            existing: RowCount::new(directory.len()),
            renamed,
            added,
            unrenamed,
            unadded,
            unchecked,
            uncreated,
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
        let mut tables = Vec::new();
        for table in SinkTable::LOADED {
            if !needed.contains(&table) {
                continue;
            }
            let columns = self.columns(target, table).await;
            let found = directory.get(&table);
            match (found, columns) {
                (
                    Some(_),
                    Columns::Unchecked
                    | Columns::Checked
                    | Columns::Unrenamed
                    | Columns::Uncreated
                    | Columns::Mistyped,
                )
                | (None, Columns::Uncreated) => tables.push((table, found, columns)),
                (
                    None,
                    Columns::Unchecked | Columns::Checked | Columns::Unrenamed | Columns::Mistyped,
                ) => {
                    return Err(SinkFailure::TablesMissing);
                }
            }
        }
        let mut report = LoadReport::default();
        for (table, found, columns) in tables {
            let (counts, mark) = match found {
                Some(database_id) => {
                    load_table(&self.http, (table, database_id), batch, columns).await
                }
                None => (all_failed(table, batch), None),
            };
            if let Some(columns_now) = mark {
                self.mark(target, table, columns_now).await;
            }
            report.tables.push(TableLoad { table, counts });
        }
        Ok(report)
    }

    async fn mistyped_tables(&self, target: SinkTarget) -> BTreeSet<SinkTable> {
        self.checked
            .lock()
            .await
            .of(target)
            .iter()
            .filter_map(|(table, columns)| match columns {
                Columns::Mistyped => Some(*table),
                Columns::Unchecked | Columns::Checked | Columns::Unrenamed | Columns::Uncreated => {
                    None
                }
            })
            .collect()
    }

    async fn record_run(
        &self,
        target: SinkTarget,
        run: &RunRecord,
    ) -> Result<RunLogged, SinkFailure> {
        self.record_run_noted(target, run, None).await
    }
}
