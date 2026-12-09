use std::collections::BTreeMap;

use crate::estimates::codec::invalid;
use crate::rule_signal_outcomes::{decode_direction, decode_horizon, decode_outcome_payload};
use crate::{Database, SqliteRepositories, shared::opened, sql::signal_responses as sql};
use application::{RecordOutcome, SignalResponseRepository, SystemPort, SystemPortError};
use domain::{
    BuySignalOccurrenceId, CalendarDate, CalendarYear, DayNumber, InstrumentId, MonthNumber,
    OutcomeHorizon, RuleScorecardEntry, RuleSignalSnapshotId, RuleSnapshotHead, RuleVersion,
    SignalResponse, SignalResponseKind, StoredRuleOutcomeState,
};
use rusqlite::{Connection, OptionalExtension, params};

const fn response_code(kind: SignalResponseKind) -> &'static str {
    match kind {
        SignalResponseKind::Executed => "executed",
        SignalResponseKind::Skipped => "skipped",
    }
}

pub(crate) fn decode_response(code: &str) -> rusqlite::Result<SignalResponseKind> {
    match code {
        "executed" => Ok(SignalResponseKind::Executed),
        "skipped" => Ok(SignalResponseKind::Skipped),
        _ => Err(invalid(())),
    }
}

fn load_heads(
    connection: &Connection,
    instrument: &str,
) -> rusqlite::Result<Vec<RuleSnapshotHead>> {
    let mut statement = connection.prepare(sql::SNAPSHOT_HEADS)?;
    statement
        .query_map([instrument], |row| {
            Ok(RuleSnapshotHead {
                snapshot_id: RuleSignalSnapshotId::try_new(&row.get::<_, String>(0)?)
                    .map_err(invalid)?,
                occurrence_id: match row.get::<_, Option<String>>(1)? {
                    Some(raw) => Some(BuySignalOccurrenceId::try_new(&raw).map_err(invalid)?),
                    None => None,
                },
                direction: decode_direction(&row.get::<_, String>(2)?)?,
            })
        })?
        .collect()
}

type OutcomesBySnapshot = BTreeMap<String, Vec<(OutcomeHorizon, StoredRuleOutcomeState)>>;

fn load_outcomes(connection: &Connection) -> rusqlite::Result<OutcomesBySnapshot> {
    let mut statement = connection.prepare(sql::SCORECARD_OUTCOMES)?;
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

fn load_entries(connection: &Connection) -> rusqlite::Result<Vec<RuleScorecardEntry>> {
    let mut outcomes = load_outcomes(connection)?;
    let mut statement = connection.prepare(sql::SCORECARD_SNAPSHOTS)?;
    let rows = statement
        .query_map([], |row| {
            let snapshot: String = row.get(0)?;
            let direction = decode_direction(&row.get::<_, String>(1)?)?;
            let rule_version = RuleVersion::try_new(&row.get::<_, String>(2)?).map_err(invalid)?;
            let signal_date = CalendarDate::from_parts(
                CalendarYear::new(i32::try_from(row.get::<_, i64>(3)?).map_err(invalid)?),
                MonthNumber::new(u8::try_from(row.get::<_, i64>(4)?).map_err(invalid)?),
                DayNumber::new(u8::try_from(row.get::<_, i64>(5)?).map_err(invalid)?),
            )
            .map_err(invalid)?;
            let response = match row.get::<_, Option<String>>(6)? {
                Some(code) => Some(decode_response(&code)?),
                None => None,
            };
            Ok((snapshot, direction, rule_version, signal_date, response))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(
            |(snapshot, direction, rule_version, signal_date, response)| RuleScorecardEntry {
                direction,
                rule_version,
                signal_date,
                response,
                outcomes: outcomes.remove(&snapshot).into_iter().flatten().collect(),
            },
        )
        .collect())
}

#[derive(Debug)]
pub struct SignalResponseStore<'database> {
    database: &'database Database,
}

impl<'database> SignalResponseStore<'database> {
    #[must_use]
    pub const fn new(database: &'database Database) -> Self {
        Self { database }
    }
}

impl SignalResponseRepository for SignalResponseStore<'_> {
    async fn snapshot_heads(
        &self,
        instrument: &InstrumentId,
    ) -> Result<Vec<RuleSnapshotHead>, SystemPortError> {
        let owned = instrument.as_str().to_owned();
        self.database
            .read(move |connection| load_heads(connection, &owned))
            .await
    }

    async fn record_response(
        &self,
        response: &SignalResponse,
    ) -> Result<RecordOutcome, SystemPortError> {
        let snapshot_id = response.snapshot_id().as_str().to_owned();
        let kind = response_code(response.kind());
        let proposal = response
            .proposal()
            .map(|id| id.as_client_order_id().as_str().to_owned());
        let at = response.responded_at();
        self.database
            .write(move |tx| {
                let exists: Option<i64> = tx
                    .query_row(sql::RESPONSE_EXISTS, [&snapshot_id], |row| row.get(0))
                    .optional()?;
                if exists.is_some() {
                    return Ok(RecordOutcome::AlreadyRecorded);
                }
                tx.execute(
                    sql::INSERT_RESPONSE,
                    params![
                        snapshot_id,
                        kind,
                        proposal,
                        *at.utc_seconds().as_i64(),
                        i64::from(*at.nanosecond().as_u32()),
                        i64::from(*at.offset_seconds().as_i32())
                    ],
                )?;
                Ok(RecordOutcome::Recorded)
            })
            .await
    }

    async fn scorecard_entries(&self) -> Result<Vec<RuleScorecardEntry>, SystemPortError> {
        self.database.read(load_entries).await
    }
}

impl SignalResponseRepository for SqliteRepositories {
    async fn snapshot_heads(
        &self,
        instrument: &InstrumentId,
    ) -> Result<Vec<RuleSnapshotHead>, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        SignalResponseStore::new(database)
            .snapshot_heads(instrument)
            .await
    }

    async fn record_response(
        &self,
        response: &SignalResponse,
    ) -> Result<RecordOutcome, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        SignalResponseStore::new(database)
            .record_response(response)
            .await
    }

    async fn scorecard_entries(&self) -> Result<Vec<RuleScorecardEntry>, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        SignalResponseStore::new(database).scorecard_entries().await
    }
}
