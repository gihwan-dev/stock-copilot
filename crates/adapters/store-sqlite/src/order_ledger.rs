use application::{
    AuditEntry, AuditKind, ConsumptionOutcome, ConsumptionStatus, OrderRateRepository,
    ProposalConsumptionRepository, ProposalStanding, SystemFailure, SystemPort, SystemPortError,
    ValidationReportRepository, WriteCompleted,
};
use domain::{
    AccountId, ClientOrderId, Currency, HistoricalOrderTerms, HourlyOrderLimit, InstrumentId,
    Money, NumericInput, OrderTerms, ProposalId, Quantity, ResolvedOrderInstrument,
    SellOrderQuantity, TimeInterval, Timestamp, UsdOrderAmount, ValidationReport,
    WholeOrderQuantity,
};
use rusqlite::OptionalExtension;

use crate::estimates::codec::{Decoder, invalid, take_timestamp};
use crate::shared::opened;
use crate::signals::{all_masters, decode_draft_evidence};
use crate::sql::{audit as audit_sql, order_rate as rate_sql, signals as signals_sql};
use crate::{OrderRateStore, ProposalConsumptionStore, SqliteRepositories, ValidationReportStore};

const REPOSITORY: SystemPort = SystemPort::Repository;

impl OrderRateRepository for SqliteRepositories {
    async fn hourly_limit(&self) -> Result<Option<HourlyOrderLimit>, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), REPOSITORY)?;
        OrderRateStore::new(database).hourly_limit().await
    }

    async fn recent_submission_times(
        &self,
        since: Timestamp,
    ) -> Result<Vec<Timestamp>, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), REPOSITORY)?;
        OrderRateStore::new(database)
            .recent_submission_times(since)
            .await
    }
}

impl ProposalConsumptionRepository for SqliteRepositories {
    async fn consume(&self, proposal: &ProposalId) -> Result<ConsumptionOutcome, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), REPOSITORY)?;
        ProposalConsumptionRepository::consume(&ProposalConsumptionStore::new(database), proposal)
            .await
    }

    async fn status(&self, proposal: &ProposalId) -> Result<ConsumptionStatus, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), REPOSITORY)?;
        ProposalConsumptionRepository::status(&ProposalConsumptionStore::new(database), proposal)
            .await
    }
}

impl ValidationReportRepository for SqliteRepositories {
    async fn append(
        &self,
        proposal: &ProposalId,
        reports: &[ValidationReport],
    ) -> Result<WriteCompleted, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), REPOSITORY)?;
        ValidationReportRepository::append(&ValidationReportStore::new(database), proposal, reports)
            .await
    }

    async fn history(
        &self,
        proposal: &ProposalId,
    ) -> Result<Vec<ValidationReport>, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), REPOSITORY)?;
        ValidationReportRepository::history(&ValidationReportStore::new(database), proposal).await
    }
}

pub async fn commit_prepared_submission(
    repositories: &SqliteRepositories,
    proposal: &ProposalId,
    client_order_id: &ClientOrderId,
    prepared_at: Timestamp,
) -> Result<ConsumptionOutcome, SystemPortError> {
    let guard = repositories.shared().read().await;
    let database = opened(guard.as_ref(), SystemPort::AuditLog)?;
    let owned = proposal.clone();
    let encoded = crate::audit::encode(&AuditEntry::new(
        prepared_at,
        AuditKind::SubmissionPrepared(client_order_id.clone()),
    ));
    let seconds = *prepared_at.utc_seconds().as_i64();
    let nanos = i64::from(*prepared_at.nanosecond().as_u32());
    let offset = i64::from(*prepared_at.offset_seconds().as_i32());
    database
        .write(move |transaction| {
            match crate::proposal_consumption::consume(transaction, &owned)? {
                ConsumptionOutcome::AlreadyConsumed => Ok(ConsumptionOutcome::AlreadyConsumed),
                ConsumptionOutcome::Recorded => {
                    let _audit = crate::audit::append(transaction, &encoded)?;
                    match transaction.execute(
                        rate_sql::INSERT_SUBMISSION,
                        rusqlite::params![seconds, nanos, offset],
                    )? {
                        1 => Ok(ConsumptionOutcome::Recorded),
                        _ => Err(rusqlite::Error::InvalidQuery),
                    }
                }
            }
        })
        .await
}

pub async fn proposal_instrument(
    repositories: &SqliteRepositories,
    proposal: &ProposalId,
) -> Result<Option<InstrumentId>, SystemPortError> {
    let guard = repositories.shared().read().await;
    let database = opened(guard.as_ref(), REPOSITORY)?;
    let wanted = String::from(proposal.as_client_order_id().as_str());
    let stored: Option<String> = database
        .read(move |connection| {
            OptionalExtension::optional(connection.query_row(
                crate::sql::signals::DRAFT_INSTRUMENT_BY_ID,
                [wanted],
                |row| row.get(0),
            ))
        })
        .await?;
    stored
        .map(|text| {
            InstrumentId::try_new(&text)
                .map_err(|_error| SystemPortError::new(REPOSITORY, SystemFailure::InvalidData))
        })
        .transpose()
}

pub async fn current_proposal(
    repositories: &SqliteRepositories,
    instrument: &InstrumentId,
) -> Result<Option<ProposalId>, SystemPortError> {
    let guard = repositories.shared().read().await;
    let database = opened(guard.as_ref(), REPOSITORY)?;
    let wanted = String::from(instrument.as_str());
    let stored: Option<String> = database
        .read(move |connection| {
            OptionalExtension::optional(connection.query_row(
                crate::sql::signals::CURRENT_UNCONSUMED_DRAFT,
                [wanted],
                |row| row.get(0),
            ))
        })
        .await?;
    stored
        .map(|text| {
            ClientOrderId::try_new(&text)
                .map(ProposalId::new)
                .map_err(|_error| SystemPortError::new(REPOSITORY, SystemFailure::InvalidData))
        })
        .transpose()
}

pub async fn proposal_standing(
    repositories: &SqliteRepositories,
    proposal: &ProposalId,
) -> Result<ProposalStanding, SystemPortError> {
    let Some(instrument) = proposal_instrument(repositories, proposal).await? else {
        return Ok(ProposalStanding::NotCurrent);
    };
    match current_proposal(repositories, &instrument).await? {
        Some(current) if &current == proposal => Ok(ProposalStanding::Current),
        Some(_) | None => Ok(ProposalStanding::NotCurrent),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPreparedSubmission {
    pub client_order_id: ClientOrderId,
    pub account_id: AccountId,
    pub instrument: ResolvedOrderInstrument,
    pub terms: OrderTerms,
    pub prepared_at: Timestamp,
}

fn parse_whole(text: &str) -> rusqlite::Result<WholeOrderQuantity> {
    let input = NumericInput::try_new(text).map_err(invalid)?;
    let quantity = Quantity::parse(&input).map_err(invalid)?;
    WholeOrderQuantity::try_new(quantity).map_err(invalid)
}

fn parse_sell_qty(text: &str) -> rusqlite::Result<SellOrderQuantity> {
    let input = NumericInput::try_new(text).map_err(invalid)?;
    let quantity = Quantity::parse(&input).map_err(invalid)?;
    SellOrderQuantity::try_new(quantity).map_err(invalid)
}

fn parse_usd_amount(text: &str) -> rusqlite::Result<UsdOrderAmount> {
    let input = NumericInput::try_new(text).map_err(invalid)?;
    let money = Money::parse(&input, Currency::Usd).map_err(invalid)?;
    UsdOrderAmount::try_new(money).map_err(invalid)
}

fn order_terms_from_historical(terms: HistoricalOrderTerms) -> rusqlite::Result<OrderTerms> {
    match terms {
        HistoricalOrderTerms::KrLimit {
            side,
            quantity,
            price,
        } => Ok(OrderTerms::KrLimit {
            side,
            quantity: parse_whole(quantity.display_text().as_str())?,
            price,
        }),
        HistoricalOrderTerms::KrMarket { side, quantity } => Ok(OrderTerms::KrMarket {
            side,
            quantity: parse_whole(quantity.display_text().as_str())?,
        }),
        HistoricalOrderTerms::UsLimit {
            side,
            quantity,
            price,
        } => Ok(OrderTerms::UsLimit {
            side,
            quantity: parse_whole(quantity.display_text().as_str())?,
            price,
        }),
        HistoricalOrderTerms::UsMarketBuy { quantity } => Ok(OrderTerms::UsMarketBuy {
            quantity: parse_whole(quantity.display_text().as_str())?,
        }),
        HistoricalOrderTerms::UsMarketSell { quantity } => Ok(OrderTerms::UsMarketSell {
            quantity: parse_sell_qty(quantity.display_text().as_str())?,
        }),
        HistoricalOrderTerms::UsMarketAmountBuy { amount } => Ok(OrderTerms::UsMarketAmountBuy {
            amount: parse_usd_amount(amount.display_text().as_str())?,
        }),
    }
}

fn decode_prepared_audit_row(
    at_payload: &str,
    payload: &str,
) -> rusqlite::Result<(Timestamp, ClientOrderId)> {
    let mut at_dec = Decoder::new(at_payload);
    let prepared_at = take_timestamp(&mut at_dec)?;
    at_dec.finish()?;
    let mut payload_dec = Decoder::new(payload);
    let raw_id = payload_dec.next()?;
    payload_dec.finish()?;
    let client_order_id = ClientOrderId::try_new(raw_id).map_err(invalid)?;
    Ok((prepared_at, client_order_id))
}

fn read_prepared_submissions(
    connection: &rusqlite::Connection,
    window: TimeInterval,
) -> rusqlite::Result<Vec<StoredPreparedSubmission>> {
    let masters = all_masters(connection)?;
    let mut statement = connection.prepare(audit_sql::PREPARED_SUBMISSIONS)?;
    let mut rows = statement.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let at_payload: String = row.get(0)?;
        let payload: String = row.get(1)?;
        let (prepared_at, client_order_id) = decode_prepared_audit_row(&at_payload, &payload)?;
        if prepared_at < window.start() || prepared_at > window.end() {
            continue;
        }
        let draft_row: Option<(String, String)> = connection
            .query_row(
                signals_sql::LATEST_DRAFT_EVIDENCE_BY_ID,
                [client_order_id.as_str()],
                |record| Ok((record.get(0)?, record.get(1)?)),
            )
            .optional()?;
        let Some((instrument_raw, evidence_raw)) = draft_row else {
            continue;
        };
        let instrument_id = InstrumentId::try_new(&instrument_raw).map_err(invalid)?;
        let evidence = decode_draft_evidence(&evidence_raw)?;
        let Some(master) = masters
            .iter()
            .find(|entry| entry.row().instrument_id == instrument_id)
        else {
            continue;
        };
        let proposal = evidence.restore(master).map_err(invalid)?;
        let intent = proposal.intent();
        let terms = order_terms_from_historical(intent.terms())?;
        out.push(StoredPreparedSubmission {
            client_order_id,
            account_id: intent.account_id().clone(),
            instrument: intent.instrument().clone(),
            terms,
            prepared_at,
        });
    }
    Ok(out)
}

pub async fn load_prepared_submissions(
    repositories: &SqliteRepositories,
    window: TimeInterval,
) -> Result<Vec<StoredPreparedSubmission>, SystemPortError> {
    let guard = repositories.shared().read().await;
    let database = opened(guard.as_ref(), REPOSITORY)?;
    database
        .read(move |connection| read_prepared_submissions(connection, window))
        .await
        .map_err(|_error| SystemPortError::new(REPOSITORY, SystemFailure::InvalidData))
}

#[cfg(test)]
mod prepared_tests;
#[cfg(test)]
mod standing_tests;
#[cfg(test)]
mod tests;
