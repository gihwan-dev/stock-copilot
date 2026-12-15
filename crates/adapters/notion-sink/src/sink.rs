use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use application::{
    CollectBatch, CollectRecord, CollectSink, LoadReport, PreparedTables, RowCount, RunLogged,
    RunRecord, SinkFailure, SinkTable, SinkTarget, TableCounts, TableLoad, TableWriteMode,
};
use serde_json::{Value, json};

use crate::endpoint::NotionEndpoint;
use crate::http::{BuildError, NotionHttp, NotionToken, Verb};
use crate::pace::{PaceClock, RequestPacer};
use crate::rows::{
    Row, current_holding_row, disclosure_row, holding_key, news_row, price_row, snapshot_row,
    summary_row, transaction_row,
};
use crate::run_log::run_row;
use crate::schema::schema;
use crate::wire::{
    ExistingRow, child_database_title, existing_row, next_cursor, notion_id, results,
};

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
    pub data: NotionPageId,
    pub test: NotionPageId,
}

pub struct NotionSink {
    http: NotionHttp,
    pages: NotionPages,
}

impl fmt::Debug for NotionSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NotionSink(<redacted>)")
    }
}

type Existing = BTreeMap<String, ExistingRow>;

fn record_rows(record: &CollectRecord) -> Vec<Result<Row, crate::properties::PropertyError>> {
    match record {
        CollectRecord::CurrentHoldings(holdings) => holdings
            .holdings
            .iter()
            .map(|line| current_holding_row(&holdings.account, holdings.as_of.as_str(), line))
            .collect(),
        CollectRecord::HoldingSnapshot(snapshot) => vec![snapshot_row(
            snapshot.date.as_str(),
            &snapshot.account,
            &snapshot.holding,
        )],
        CollectRecord::AccountSummary(summary) => vec![summary_row(summary)],
        CollectRecord::Transaction(trade) => vec![transaction_row(trade)],
        CollectRecord::Disclosure(item) => vec![disclosure_row(item)],
        CollectRecord::News(item) => vec![news_row(item)],
        CollectRecord::DailyPrice(price) => vec![price_row(price)],
    }
}

fn listed_table(block: &Value) -> Option<SinkTable> {
    let title = child_database_title(block)?;
    SinkTable::ALL
        .into_iter()
        .find(|table| table.to_string() == title)
}

fn absorb_tables(
    found: &mut BTreeMap<SinkTable, String>,
    listing: &Value,
) -> Result<(), SinkFailure> {
    for block in results(listing)? {
        if let Some(table) = listed_table(block)
            && let std::collections::btree_map::Entry::Vacant(slot) = found.entry(table)
        {
            slot.insert(notion_id(block, "/id")?);
        }
    }
    Ok(())
}

fn add_failed(counts: &mut TableCounts) {
    counts.failed = counts.failed.plus_one();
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
        })
    }

    const fn page(&self, target: SinkTarget) -> &NotionPageId {
        match target {
            SinkTarget::Data => &self.pages.data,
            SinkTarget::Test => &self.pages.test,
        }
    }

    async fn directory(
        &self,
        page: &NotionPageId,
    ) -> Result<BTreeMap<SinkTable, String>, SinkFailure> {
        let mut found = BTreeMap::new();
        let mut cursor: Option<String> = None;
        loop {
            let path = cursor.as_ref().map_or_else(
                || format!("/v1/blocks/{}/children?page_size=100", page.as_str()),
                |next| {
                    format!(
                        "/v1/blocks/{}/children?page_size=100&start_cursor={next}",
                        page.as_str()
                    )
                },
            );
            let listing = self.http.call(Verb::Get, &path, None).await?;
            absorb_tables(&mut found, &listing)?;
            cursor = next_cursor(&listing);
            if cursor.is_none() {
                return Ok(found);
            }
        }
    }

    async fn data_source(&self, database_id: &str) -> Result<String, SinkFailure> {
        let database = self
            .http
            .call(Verb::Get, &format!("/v1/databases/{database_id}"), None)
            .await?;
        notion_id(&database, "/data_sources/0/id")
    }

    async fn create_table(&self, page: &NotionPageId, table: SinkTable) -> Result<(), SinkFailure> {
        let body = json!({
            "parent": { "type": "page_id", "page_id": page.as_str() },
            "title": [{ "type": "text", "text": { "content": table.to_string() } }],
            "initial_data_source": { "properties": schema(table) },
        });
        let created = self
            .http
            .call(Verb::Post, "/v1/databases", Some(&body))
            .await?;
        if notion_id(&created, "/data_sources/0/id").is_ok() {
            return Ok(());
        }
        let database_id = notion_id(&created, "/id")?;
        self.data_source(&database_id).await.map(|_source| ())
    }

    async fn existing(&self, source: &str) -> Result<Existing, SinkFailure> {
        let mut rows = Existing::new();
        let mut cursor: Option<String> = None;
        loop {
            let body = cursor.as_ref().map_or_else(
                || json!({ "page_size": 100_u8 }),
                |next| json!({ "page_size": 100_u8, "start_cursor": next }),
            );
            let listing = self
                .http
                .call(
                    Verb::Post,
                    &format!("/v1/data_sources/{source}/query"),
                    Some(&body),
                )
                .await?;
            for (key, row) in results(&listing)?.iter().filter_map(existing_row) {
                rows.entry(key).or_insert(row);
            }
            cursor = next_cursor(&listing);
            if cursor.is_none() {
                return Ok(rows);
            }
        }
    }

    async fn create_page(&self, source: &str, properties: &Value) -> Result<String, SinkFailure> {
        let body = json!({
            "parent": { "type": "data_source_id", "data_source_id": source },
            "properties": properties,
        });
        let created = self.http.call(Verb::Post, "/v1/pages", Some(&body)).await?;
        notion_id(&created, "/id")
    }

    async fn patch_page(&self, page_id: &str, body: &Value) -> Result<(), SinkFailure> {
        self.http
            .call(Verb::Patch, &format!("/v1/pages/{page_id}"), Some(body))
            .await
            .map(|_page| ())
    }

    async fn append(
        &self,
        source: &str,
        existing: &Existing,
        records: &[&CollectRecord],
    ) -> TableCounts {
        let mut counts = TableCounts::default();
        let mut known: BTreeSet<String> = existing.keys().cloned().collect();
        for built in records.iter().flat_map(|record| record_rows(record)) {
            match built {
                Err(_error) => add_failed(&mut counts),
                Ok(row) if known.contains(&row.key) => counts.skipped = counts.skipped.plus_one(),
                Ok(row) => match self.create_page(source, &row.properties).await {
                    Ok(_page) => {
                        counts.added = counts.added.plus_one();
                        known.insert(row.key);
                    }
                    Err(_failure) => add_failed(&mut counts),
                },
            }
        }
        counts
    }

    async fn upsert(
        &self,
        source: &str,
        pages: &mut BTreeMap<String, String>,
        row: Row,
        counts: &mut TableCounts,
    ) {
        if let Some(page_id) = pages.get(&row.key) {
            match self
                .patch_page(page_id, &json!({ "properties": row.properties }))
                .await
            {
                Ok(()) => counts.updated = counts.updated.plus_one(),
                Err(_failure) => add_failed(counts),
            }
            return;
        }
        match self.create_page(source, &row.properties).await {
            Ok(page_id) => {
                counts.added = counts.added.plus_one();
                pages.insert(row.key, page_id);
            }
            Err(_failure) => add_failed(counts),
        }
    }

    async fn overwrite(
        &self,
        source: &str,
        existing: &Existing,
        records: &[&CollectRecord],
    ) -> TableCounts {
        let mut counts = TableCounts::default();
        let mut pages: BTreeMap<String, String> = existing
            .iter()
            .map(|(key, row)| (key.clone(), row.page_id.clone()))
            .collect();
        for record in records {
            let CollectRecord::CurrentHoldings(holdings) = record else {
                continue;
            };
            let kept: BTreeSet<String> = holdings
                .holdings
                .iter()
                .map(|line| holding_key(&holdings.account, line))
                .collect();
            for built in record_rows(record) {
                match built {
                    Ok(row) => self.upsert(source, &mut pages, row, &mut counts).await,
                    Err(_error) => add_failed(&mut counts),
                }
            }
            let account = Some(holdings.account.as_str());
            for (_key, row) in existing
                .iter()
                .filter(|(key, row)| row.account.as_deref() == account && !kept.contains(*key))
            {
                match self
                    .patch_page(&row.page_id, &json!({ "in_trash": true }))
                    .await
                {
                    Ok(()) => counts.archived = counts.archived.plus_one(),
                    Err(_failure) => add_failed(&mut counts),
                }
            }
        }
        counts
    }

    async fn load_table(
        &self,
        table: SinkTable,
        database_id: &str,
        batch: &CollectBatch,
    ) -> TableCounts {
        let records: Vec<&CollectRecord> = batch
            .as_records()
            .iter()
            .filter(|record| record.table() == table)
            .collect();
        let prepared = match self.data_source(database_id).await {
            Ok(source) => self.existing(&source).await.map(|rows| (source, rows)),
            Err(failure) => Err(failure),
        };
        match prepared {
            Ok((source, existing)) => match table.write_mode() {
                TableWriteMode::AppendOnly => self.append(&source, &existing, &records).await,
                TableWriteMode::Overwrite => self.overwrite(&source, &existing, &records).await,
            },
            Err(_failure) => TableCounts {
                failed: records.iter().fold(RowCount::default(), |sum, record| {
                    sum.plus(RowCount::new(record_rows(record).len()))
                }),
                ..TableCounts::default()
            },
        }
    }
}

impl CollectSink for NotionSink {
    async fn prepare_tables(&self, target: SinkTarget) -> Result<PreparedTables, SinkFailure> {
        let page = self.page(target);
        let directory = self.directory(page).await?;
        let mut created = RowCount::default();
        for table in SinkTable::ALL {
            if !directory.contains_key(&table) {
                self.create_table(page, table).await?;
                created = created.plus_one();
            }
        }
        Ok(PreparedTables {
            created,
            existing: RowCount::new(directory.len()),
        })
    }

    async fn load_records(
        &self,
        target: SinkTarget,
        batch: &CollectBatch,
    ) -> Result<LoadReport, SinkFailure> {
        let directory = self.directory(self.page(target)).await?;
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
            let counts = self.load_table(table, database_id, batch).await;
            report.tables.push(TableLoad { table, counts });
        }
        Ok(report)
    }

    async fn record_run(
        &self,
        target: SinkTarget,
        run: &RunRecord,
    ) -> Result<RunLogged, SinkFailure> {
        let directory = self.directory(self.page(target)).await?;
        let database_id = directory
            .get(&SinkTable::RunLog)
            .ok_or(SinkFailure::TablesMissing)?;
        let source = self.data_source(database_id).await?;
        let row = run_row(run).map_err(|_error| SinkFailure::InvalidResponse)?;
        self.create_page(&source, &row.properties)
            .await
            .map(|_page| RunLogged)
    }
}
