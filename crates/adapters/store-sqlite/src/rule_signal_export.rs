use std::collections::BTreeMap;

use application::{RuleSignalExportRepository, SystemPort, SystemPortError};
use domain::{
    CalendarDate, CalendarYear, DayNumber, ExportHorizonOutcome, MonthNumber, OutcomeHorizon,
    RuleResponseGroup, RuleSignalExportEntry, RuleSignalExportEntryParts, RuleSignalExportEvidence,
    RuleSignalExportEvidenceParts, RuleSignalExportHorizon, RuleSignalKind, RuleVersion,
    SignalResponseKind, StoredRuleOutcomeState, Symbol,
};
use rusqlite::Connection;

use crate::estimates::codec::invalid;
use crate::rule_signal_outcomes::{
    decode_direction, decode_horizon, decode_market, decode_outcome_payload,
    decode_snapshot_payload, decode_timestamp,
};
use crate::signal_responses::decode_response;
use crate::{Database, SqliteRepositories, shared::opened, sql::signal_responses as sql};

type OutcomesBySnapshot = BTreeMap<String, Vec<(OutcomeHorizon, StoredRuleOutcomeState)>>;

fn load_export_outcomes(connection: &Connection) -> rusqlite::Result<OutcomesBySnapshot> {
    let mut statement = connection.prepare(sql::EXPORT_OUTCOMES)?;
    let rows = statement
        .query_map([], |row| {
            let snapshot: String = row.get(0)?;
            let horizon = decode_horizon(row.get(1)?)?;
            let status: String = row.get(2)?;
            let payload: String = row.get(3)?;
            Ok((
                snapshot,
                horizon,
                decode_outcome_payload(&status, &payload)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut grouped = OutcomesBySnapshot::new();
    for (snapshot, horizon, state) in rows {
        grouped.entry(snapshot).or_default().push((horizon, state));
    }
    Ok(grouped)
}

fn outcome_for_horizon(
    horizon: OutcomeHorizon,
    outcomes: &[(OutcomeHorizon, StoredRuleOutcomeState)],
) -> RuleSignalExportHorizon {
    let state = outcomes
        .iter()
        .rev()
        .find(|(recorded, _)| *recorded == horizon)
        .map_or(ExportHorizonOutcome::Pending, |(_, found)| match *found {
            StoredRuleOutcomeState::Resolved(resolved) => ExportHorizonOutcome::Resolved(resolved),
            StoredRuleOutcomeState::Unavailable(reason) => {
                ExportHorizonOutcome::Unavailable(reason)
            }
        });
    RuleSignalExportHorizon::new(horizon, state)
}

const fn map_response(response: Option<SignalResponseKind>) -> RuleResponseGroup {
    match response {
        Some(SignalResponseKind::Executed) => RuleResponseGroup::Executed,
        Some(SignalResponseKind::Skipped) => RuleResponseGroup::Skipped,
        None => RuleResponseGroup::Unanswered,
    }
}

struct ExportSnapshotRow {
    snapshot_id: String,
    market: domain::KnownMarket,
    symbol: Symbol,
    direction: domain::RuleSignalDirection,
    signal_date: CalendarDate,
    raised_at: domain::Timestamp,
    rule_version: RuleVersion,
    decoded: crate::rule_signal_outcomes::DecodedSnapshotPayload,
    response: Option<SignalResponseKind>,
}

fn decode_export_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExportSnapshotRow> {
    let snapshot_id: String = row.get(0)?;
    let market = decode_market(&row.get::<_, String>(1)?)?;
    let symbol = Symbol::try_new(&row.get::<_, String>(2)?).map_err(invalid)?;
    let direction = decode_direction(&row.get::<_, String>(3)?)?;
    let signal_date = CalendarDate::from_parts(
        CalendarYear::new(i32::try_from(row.get::<_, i64>(4)?).map_err(invalid)?),
        MonthNumber::new(u8::try_from(row.get::<_, i64>(5)?).map_err(invalid)?),
        DayNumber::new(u8::try_from(row.get::<_, i64>(6)?).map_err(invalid)?),
    )
    .map_err(invalid)?;
    let raised_at = decode_timestamp(row.get(7)?, row.get(8)?, row.get(9)?)?;
    let rule_version = RuleVersion::try_new(&row.get::<_, String>(10)?).map_err(invalid)?;
    let decoded = decode_snapshot_payload(&row.get::<_, String>(11)?)?;
    let response = match row.get::<_, Option<String>>(12)? {
        Some(code) => Some(decode_response(&code)?),
        None => None,
    };
    Ok(ExportSnapshotRow {
        snapshot_id,
        market,
        symbol,
        direction,
        signal_date,
        raised_at,
        rule_version,
        decoded,
        response,
    })
}

fn build_export_entry(
    row: ExportSnapshotRow,
    recorded: &[(OutcomeHorizon, StoredRuleOutcomeState)],
) -> RuleSignalExportEntry {
    RuleSignalExportEntry::from_parts(RuleSignalExportEntryParts {
        symbol: row.symbol,
        market: row.market,
        signal_kind: RuleSignalKind::from_direction(row.direction),
        rule_version: row.rule_version,
        signal_date: row.signal_date,
        raised_at: row.raised_at,
        evidence: RuleSignalExportEvidence::from_parts(RuleSignalExportEvidenceParts {
            buy_verdict: row.decoded.buy_verdict,
            checks: row.decoded.checks,
            volume: row.decoded.volume,
            stop_state: row.decoded.stop_state,
            measurements: row.decoded.measurements,
        }),
        response: map_response(row.response),
        outcomes: [
            outcome_for_horizon(OutcomeHorizon::Five, recorded),
            outcome_for_horizon(OutcomeHorizon::Twenty, recorded),
            outcome_for_horizon(OutcomeHorizon::Sixty, recorded),
        ],
    })
}

fn load_export_entries(connection: &Connection) -> rusqlite::Result<Vec<RuleSignalExportEntry>> {
    let mut outcomes = load_export_outcomes(connection)?;
    let mut statement = connection.prepare(sql::EXPORT_SNAPSHOTS)?;
    let rows = statement
        .query_map([], decode_export_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let recorded: Vec<(OutcomeHorizon, StoredRuleOutcomeState)> = outcomes
                .remove(&row.snapshot_id)
                .into_iter()
                .flatten()
                .collect();
            build_export_entry(row, &recorded)
        })
        .collect())
}

#[derive(Debug)]
pub struct RuleSignalExportStore<'database> {
    database: &'database Database,
}

impl<'database> RuleSignalExportStore<'database> {
    #[must_use]
    pub const fn new(database: &'database Database) -> Self {
        Self { database }
    }
}

impl RuleSignalExportRepository for RuleSignalExportStore<'_> {
    async fn export_entries(&self) -> Result<Vec<RuleSignalExportEntry>, SystemPortError> {
        self.database.read(load_export_entries).await
    }
}

impl RuleSignalExportRepository for SqliteRepositories {
    async fn export_entries(&self) -> Result<Vec<RuleSignalExportEntry>, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        RuleSignalExportStore::new(database).export_entries().await
    }
}
