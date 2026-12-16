use std::collections::BTreeSet;

use application::{
    AccountLabel, CollectBatch, CollectRecord, CurrentHoldings, RowCount, SinkFailure, SinkTable,
    TableCounts, TableWriteMode, TradeCancel,
};
use serde_json::json;

use crate::http::NotionHttp;
use crate::pages::{Existing, create_row, deduplicate, existing, patch_page, trash};
use crate::properties::PropertyError;
use crate::rows::{
    Row, current_holding_row, disclosure_row, holding_key, news_row, price_row, snapshot_row,
    summary_row, trade_key, transaction_row,
};
use crate::tables::{EvolveFailure, data_source, evolve_in_source};
use crate::wire::ExistingRow;

pub(crate) fn record_rows(record: &CollectRecord) -> Vec<Result<Row, PropertyError>> {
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
        CollectRecord::TransactionCancel(_) => Vec::new(),
        CollectRecord::Disclosure(item) => vec![disclosure_row(item)],
        CollectRecord::News(item) => vec![news_row(item)],
        CollectRecord::DailyPrice(price) => vec![price_row(price)],
    }
}

fn planned_rows(record: &CollectRecord) -> RowCount {
    match record {
        CollectRecord::TransactionCancel(_) => RowCount::new(1),
        CollectRecord::CurrentHoldings(_)
        | CollectRecord::HoldingSnapshot(_)
        | CollectRecord::AccountSummary(_)
        | CollectRecord::Transaction(_)
        | CollectRecord::Disclosure(_)
        | CollectRecord::News(_)
        | CollectRecord::DailyPrice(_) => RowCount::new(record_rows(record).len()),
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
    let prefix = format!("{}|", account.as_str());
    existing
        .iter()
        .filter(|(key, _pages)| key.starts_with(&prefix) && !kept.contains(*key))
        .flat_map(|(_key, pages)| pages.iter())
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
                created_time: None,
            };
            pages.insert(row.key, vec![created]);
        }
        Err(_failure) => add_failed(counts),
    }
}

async fn update_by_key(
    http: &NotionHttp,
    source: &str,
    existing: Existing,
    records: &[&CollectRecord],
) -> TableCounts {
    let mut counts = TableCounts::default();
    let mut pages = existing;
    for built in records.iter().flat_map(|record| record_rows(record)) {
        match built {
            Ok(row) => upsert(http, source, &mut pages, row, &mut counts).await,
            Err(_error) => add_failed(&mut counts),
        }
    }
    counts
}

async fn archive(http: &NotionHttp, page_ids: Vec<String>, counts: &mut TableCounts) {
    for page_id in page_ids {
        match trash(http, &page_id).await {
            Ok(()) => counts.archived = counts.archived.plus_one(),
            Err(_failure) => add_failed(counts),
        }
    }
}

fn split_holdings<'batch>(
    records: &[&'batch CollectRecord],
    counts: &mut TableCounts,
) -> Vec<&'batch CurrentHoldings> {
    let mut holdings = Vec::new();
    for record in records {
        if let CollectRecord::CurrentHoldings(current) = record {
            holdings.push(current);
        } else {
            counts.failed = counts.failed.plus(planned_rows(record));
        }
    }
    holdings
}

async fn overwrite(
    http: &NotionHttp,
    source: &str,
    existing: Existing,
    records: &[&CurrentHoldings],
) -> TableCounts {
    let mut counts = TableCounts::default();
    let mut pages = existing.clone();
    for holdings in records {
        let rows = holdings
            .holdings
            .iter()
            .map(|line| current_holding_row(&holdings.account, holdings.as_of.as_str(), line));
        for built in rows {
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

fn cancels_of<'batch>(records: &[&'batch CollectRecord]) -> Vec<&'batch TradeCancel> {
    records
        .iter()
        .filter_map(|record| match record {
            CollectRecord::TransactionCancel(cancel) => Some(cancel),
            CollectRecord::CurrentHoldings(_)
            | CollectRecord::HoldingSnapshot(_)
            | CollectRecord::AccountSummary(_)
            | CollectRecord::Transaction(_)
            | CollectRecord::Disclosure(_)
            | CollectRecord::News(_)
            | CollectRecord::DailyPrice(_) => None,
        })
        .collect()
}

fn traded_keys(records: &[&CollectRecord]) -> BTreeSet<String> {
    records
        .iter()
        .filter_map(|record| match record {
            CollectRecord::Transaction(trade) => {
                trade_key(&trade.account, &trade.execution_id).ok()
            }
            CollectRecord::CurrentHoldings(_)
            | CollectRecord::HoldingSnapshot(_)
            | CollectRecord::AccountSummary(_)
            | CollectRecord::TransactionCancel(_)
            | CollectRecord::Disclosure(_)
            | CollectRecord::News(_)
            | CollectRecord::DailyPrice(_) => None,
        })
        .collect()
}

async fn withdraw(
    http: &NotionHttp,
    existing: &Existing,
    records: &[&CollectRecord],
) -> TableCounts {
    let mut counts = TableCounts::default();
    let traded = traded_keys(records);
    for cancel in cancels_of(records) {
        let Ok(key) = trade_key(&cancel.account, &cancel.execution_id) else {
            add_failed(&mut counts);
            continue;
        };
        let pages: Vec<String> = existing
            .get(&key)
            .filter(|_pages| !traded.contains(&key))
            .into_iter()
            .flatten()
            .map(|page| page.page_id.clone())
            .collect();
        if pages.is_empty() {
            counts.skipped = counts.skipped.plus_one();
        } else {
            archive(http, pages, &mut counts).await;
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
        TableWriteMode::AppendOnly => {
            let added = append(http, source, &unique, records).await;
            added.plus(withdraw(http, &unique, records).await)
        }
        TableWriteMode::UpdateByKey => update_by_key(http, source, unique, records).await,
        TableWriteMode::Overwrite => {
            let holdings = split_holdings(records, &mut counts);
            overwrite(http, source, unique, &holdings).await
        }
    };
    counts.plus(written)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Columns {
    Unchecked,
    Checked,
    Unrenamed,
    Uncreated,
    Mistyped,
}

#[derive(Debug, Clone, Copy)]
enum Rename {
    Ask,
    Skip,
}

async fn opened(
    http: &NotionHttp,
    (table, database_id): (SinkTable, &str),
    rename: Rename,
) -> Result<(String, Existing), SinkFailure> {
    let source = data_source(http, database_id).await?;
    match rename {
        Rename::Ask => {
            let _evolved = evolve_in_source(http, table, &source)
                .await
                .map_err(|failure| match failure {
                    EvolveFailure::Check(cause)
                    | EvolveFailure::Rename(cause)
                    | EvolveFailure::Add(cause) => cause,
                })?;
        }
        Rename::Skip => {}
    }
    let rows = existing(http, &source).await?;
    Ok((source, rows))
}

pub(crate) const fn columns_after(failure: SinkFailure) -> Option<Columns> {
    match failure {
        SinkFailure::ColumnTypeMismatch => Some(Columns::Mistyped),
        SinkFailure::Unauthorized
        | SinkFailure::ParentNotFound
        | SinkFailure::TablesMissing
        | SinkFailure::RateLimited
        | SinkFailure::ServiceTrouble
        | SinkFailure::Unreachable
        | SinkFailure::Rejected
        | SinkFailure::InvalidResponse
        | SinkFailure::DuplicateTables
        | SinkFailure::InvalidRecord => None,
    }
}

pub(crate) fn all_failed(table: SinkTable, batch: &CollectBatch) -> TableCounts {
    TableCounts {
        failed: batch
            .as_records()
            .iter()
            .filter(|record| record.table() == table)
            .fold(RowCount::default(), |sum, record| {
                sum.plus(planned_rows(record))
            }),
        ..TableCounts::default()
    }
}

pub(crate) async fn load_table(
    http: &NotionHttp,
    (table, database_id): (SinkTable, &str),
    batch: &CollectBatch,
    columns: Columns,
) -> (TableCounts, Option<Columns>) {
    let records: Vec<&CollectRecord> = batch
        .as_records()
        .iter()
        .filter(|record| record.table() == table)
        .collect();
    let prepared = match columns {
        Columns::Unrenamed | Columns::Mistyped => Err(None),
        Columns::Unchecked | Columns::Uncreated => opened(http, (table, database_id), Rename::Ask)
            .await
            .map_err(Some),
        Columns::Checked => opened(http, (table, database_id), Rename::Skip)
            .await
            .map_err(Some),
    };
    let failed = TableCounts {
        failed: records.iter().fold(RowCount::default(), |sum, record| {
            sum.plus(planned_rows(record))
        }),
        ..TableCounts::default()
    };
    match prepared {
        Ok((source, existing)) => (fill(http, table, &source, existing, &records).await, None),
        Err(Some(failure)) => (failed, columns_after(failure)),
        Err(None) => (failed, None),
    }
}

#[cfg(test)]
mod tests {
    use application::{
        CollectRecord, NewsItem, RecordInstant, RecordText, RecordUrl, RowCount, TableCounts,
    };

    use super::split_holdings;

    #[test]
    fn records_that_cannot_be_overwritten_count_as_failed() {
        let text = |value: &str| RecordText::try_new(String::from(value)).expect("text");
        let news = CollectRecord::News(NewsItem {
            source: text("연합뉴스"),
            id: text("n1"),
            published_at: RecordInstant::try_new(String::from("2026-12-15T09:00:00Z"))
                .expect("instant"),
            title: text("제목"),
            url: RecordUrl::try_new(String::from("https://news.example/n1")).expect("url"),
            symbols: Vec::new(),
        });
        let mut counts = TableCounts::default();
        let holdings = split_holdings(&[&news], &mut counts);
        assert_eq!(holdings.len(), 0);
        assert_eq!(counts.failed, RowCount::new(1));
    }
}
