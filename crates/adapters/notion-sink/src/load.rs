use std::collections::BTreeSet;

use application::{
    AccountLabel, CollectBatch, CollectRecord, CurrentHoldings, RowCount, SinkTable, TableCounts,
    TableWriteMode,
};
use serde_json::json;

use crate::http::NotionHttp;
use crate::pages::{Existing, create_row, deduplicate, existing, patch_page, trash};
use crate::properties::PropertyError;
use crate::rows::{
    Row, current_holding_row, disclosure_row, holding_key, news_row, price_row, snapshot_row,
    summary_row, transaction_row,
};
use crate::tables::data_source;
use crate::wire::ExistingRow;

fn record_rows(record: &CollectRecord) -> Vec<Result<Row, PropertyError>> {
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

fn add_failed(counts: &mut TableCounts) {
    counts.failed = counts.failed.plus_one();
}

fn kept_keys(holdings: &CurrentHoldings) -> Option<BTreeSet<String>> {
    holdings
        .holdings
        .iter()
        .map(|line| holding_key(&holdings.account, line).ok())
        .collect()
}

fn stale_pages(
    existing: &Existing,
    account: &AccountLabel,
    kept: &BTreeSet<String>,
) -> Vec<String> {
    existing
        .iter()
        .filter(|(key, _pages)| !kept.contains(*key))
        .flat_map(|(_key, pages)| pages.iter())
        .filter(|page| page.account.as_deref() == Some(account.as_str()))
        .map(|page| page.page_id.clone())
        .collect()
}

async fn append(
    http: &NotionHttp,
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
            Ok(row) => match create_row(http, source, &row).await {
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
    http: &NotionHttp,
    source: &str,
    pages: &mut Existing,
    row: Row,
    counts: &mut TableCounts,
) {
    let current = pages
        .get(&row.key)
        .and_then(|found| found.first())
        .map(|page| page.page_id.clone());
    if let Some(page_id) = current {
        match patch_page(http, &page_id, &json!({ "properties": row.properties })).await {
            Ok(()) => counts.updated = counts.updated.plus_one(),
            Err(_failure) => add_failed(counts),
        }
        return;
    }
    match create_row(http, source, &row).await {
        Ok(page_id) => {
            counts.added = counts.added.plus_one();
            let created = ExistingRow {
                page_id,
                account: None,
                created_time: None,
            };
            pages.insert(row.key, vec![created]);
        }
        Err(_failure) => add_failed(counts),
    }
}

async fn archive(http: &NotionHttp, page_ids: Vec<String>, counts: &mut TableCounts) {
    for page_id in page_ids {
        match trash(http, &page_id).await {
            Ok(()) => counts.archived = counts.archived.plus_one(),
            Err(_failure) => add_failed(counts),
        }
    }
}

async fn overwrite(
    http: &NotionHttp,
    source: &str,
    existing: Existing,
    records: &[&CollectRecord],
) -> TableCounts {
    let mut counts = TableCounts::default();
    let mut pages = existing.clone();
    for record in records {
        let CollectRecord::CurrentHoldings(holdings) = record else {
            continue;
        };
        for built in record_rows(record) {
            match built {
                Ok(row) => upsert(http, source, &mut pages, row, &mut counts).await,
                Err(_error) => add_failed(&mut counts),
            }
        }
        if let Some(kept) = kept_keys(holdings) {
            let stale = stale_pages(&existing, &holdings.account, &kept);
            archive(http, stale, &mut counts).await;
        }
    }
    counts
}

async fn fill(
    http: &NotionHttp,
    table: SinkTable,
    source: &str,
    existing: Existing,
    records: &[&CollectRecord],
) -> TableCounts {
    let mut counts = TableCounts::default();
    let unique = deduplicate(http, existing, &mut counts).await;
    let written = match table.write_mode() {
        TableWriteMode::AppendOnly => append(http, source, &unique, records).await,
        TableWriteMode::Overwrite => overwrite(http, source, unique, records).await,
    };
    counts.plus(written)
}

pub(crate) async fn load_table(
    http: &NotionHttp,
    table: SinkTable,
    database_id: &str,
    batch: &CollectBatch,
) -> TableCounts {
    let records: Vec<&CollectRecord> = batch
        .as_records()
        .iter()
        .filter(|record| record.table() == table)
        .collect();
    let prepared = match data_source(http, database_id).await {
        Ok(source) => existing(http, &source).await.map(|rows| (source, rows)),
        Err(failure) => Err(failure),
    };
    match prepared {
        Ok((source, existing)) => fill(http, table, &source, existing, &records).await,
        Err(_failure) => TableCounts {
            failed: records.iter().fold(RowCount::default(), |sum, record| {
                sum.plus(RowCount::new(record_rows(record).len()))
            }),
            ..TableCounts::default()
        },
    }
}
