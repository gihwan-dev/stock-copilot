use crate::estimates::codec::{Decoder, Encoder, invalid};
use crate::{Database, SqliteRepositories, shared::opened, sql::rule_signal_outcomes as sql};
use application::{
    PendingRuleSnapshot, RecordOutcome, RuleSignalSnapshotRepository, SystemPort, SystemPortError,
};
use domain::{
    BuyConditionKind, BuyRuleVerdict, BuySignalOccurrenceId, CalendarDate, CalendarYear,
    ConditionCheck, ConditionOutcome, DayNumber, InstrumentId, KnownMarket, MonthNumber,
    Nanosecond, NumericInput, OffsetSeconds, OutcomeHorizon, Ratio, ResolvedRuleOutcome,
    ResolvedRuleOutcomeParts, RuleMeasurements, RuleOutcomeEntryBasis, RuleOutcomeExitKind,
    RuleOutcomeUnavailable, RuleShortfall, RuleSignalDirection, RuleSignalOutcomeRecord,
    RuleSignalSnapshot, RuleSignalSnapshotId, RuleSignalSnapshotParts, RuleStopState, RuleVersion,
    StoredRuleOutcomeState, Symbol, Timestamp, TradingDayCount, UnixSeconds, VolumeOutcome,
};
use rusqlite::{Connection, OptionalExtension, params};

const SNAPSHOT_TAG: &str = "rule_snap_v1";
const OUTCOME_TAG: &str = "rule_out_v1";

const fn market_code(market: KnownMarket) -> &'static str {
    match market {
        KnownMarket::Kr => "kr",
        KnownMarket::Us => "us",
    }
}

pub(crate) fn decode_market(code: &str) -> rusqlite::Result<KnownMarket> {
    match code {
        "kr" => Ok(KnownMarket::Kr),
        "us" => Ok(KnownMarket::Us),
        _ => Err(invalid(())),
    }
}

const fn direction_code(direction: RuleSignalDirection) -> &'static str {
    match direction {
        RuleSignalDirection::Buy => "buy",
        RuleSignalDirection::Sell => "sell",
    }
}

pub(crate) fn decode_direction(code: &str) -> rusqlite::Result<RuleSignalDirection> {
    match code {
        "buy" => Ok(RuleSignalDirection::Buy),
        "sell" => Ok(RuleSignalDirection::Sell),
        _ => Err(invalid(())),
    }
}

const fn condition_code(kind: BuyConditionKind) -> &'static str {
    match kind {
        BuyConditionKind::CloseAboveLongAverage => "close_above_long_average",
        BuyConditionKind::ShortAverageAboveLong => "short_average_above_long",
        BuyConditionKind::NearYearHigh => "near_year_high",
        BuyConditionKind::IndexOutperformance => "index_outperformance",
        BuyConditionKind::SqueezeBreakout => "squeeze_breakout",
        BuyConditionKind::NoRiskDisclosure => "no_risk_disclosure",
    }
}

fn decode_condition(code: &str) -> rusqlite::Result<BuyConditionKind> {
    BuyConditionKind::ALL
        .into_iter()
        .find(|kind| condition_code(*kind) == code)
        .ok_or_else(|| invalid(()))
}

const fn shortfall_code(shortfall: RuleShortfall) -> &'static str {
    match shortfall {
        RuleShortfall::InsufficientBars => "insufficient_bars",
        RuleShortfall::MissingBenchmark => "missing_benchmark",
        RuleShortfall::StaleBenchmark => "stale_benchmark",
        RuleShortfall::UnorderedBars => "unordered_bars",
        RuleShortfall::CurrencyMismatch => "currency_mismatch",
        RuleShortfall::ImplausibleBars => "implausible_bars",
    }
}

fn decode_shortfall(code: &str) -> rusqlite::Result<RuleShortfall> {
    match code {
        "insufficient_bars" => Ok(RuleShortfall::InsufficientBars),
        "missing_benchmark" => Ok(RuleShortfall::MissingBenchmark),
        "stale_benchmark" => Ok(RuleShortfall::StaleBenchmark),
        "unordered_bars" => Ok(RuleShortfall::UnorderedBars),
        "currency_mismatch" => Ok(RuleShortfall::CurrencyMismatch),
        "implausible_bars" => Ok(RuleShortfall::ImplausibleBars),
        _ => Err(invalid(())),
    }
}

fn put_opt_ratio(out: &mut Encoder, value: Option<Ratio>) {
    match value {
        Some(ratio) => {
            out.push("some");
            out.push(&ratio.as_decimal().to_string());
        }
        None => out.push("none"),
    }
}

fn take_ratio(input: &mut Decoder<'_>) -> rusqlite::Result<Ratio> {
    let raw = NumericInput::try_new(input.next()?).map_err(invalid)?;
    Ratio::parse(&raw).map_err(invalid)
}

fn take_opt_ratio(input: &mut Decoder<'_>) -> rusqlite::Result<Option<Ratio>> {
    match input.next()? {
        "some" => Ok(Some(take_ratio(input)?)),
        "none" => Ok(None),
        _ => Err(invalid(())),
    }
}

fn put_date(out: &mut Encoder, date: CalendarDate) {
    out.push_i32(*date.year().as_i32());
    out.push_u8(*date.month().as_u8());
    out.push_u8(*date.day().as_u8());
}

fn take_date(input: &mut Decoder<'_>) -> rusqlite::Result<CalendarDate> {
    CalendarDate::from_parts(
        CalendarYear::new(input.next_i32()?),
        MonthNumber::new(input.next_u8()?),
        DayNumber::new(input.next_u8()?),
    )
    .map_err(invalid)
}

fn encode_snapshot_payload(snapshot: &RuleSignalSnapshot) -> String {
    let mut out = Encoder::new();
    out.push(SNAPSHOT_TAG);
    out.push(match snapshot.buy_verdict() {
        BuyRuleVerdict::Met => "met",
        BuyRuleVerdict::Unmet => "unmet",
    });
    out.push_usize(snapshot.checks().len());
    for check in snapshot.checks() {
        out.push(condition_code(check.kind()));
        match check.outcome() {
            ConditionOutcome::Met => out.push("met"),
            ConditionOutcome::Unmet => out.push("unmet"),
            ConditionOutcome::Undetermined(shortfall) => {
                out.push("undetermined");
                out.push(shortfall_code(shortfall));
            }
        }
    }
    match snapshot.volume() {
        VolumeOutcome::Normal => out.push("normal"),
        VolumeOutcome::Spike => out.push("spike"),
        VolumeOutcome::Undetermined(shortfall) => {
            out.push("undetermined");
            out.push(shortfall_code(shortfall));
        }
    }
    out.push(match snapshot.stop_state() {
        RuleStopState::Breached => "breached",
        RuleStopState::Holding => "holding",
        RuleStopState::Unavailable => "unavailable",
    });
    let measured = snapshot.measurements();
    put_opt_ratio(&mut out, measured.close_to_ma60);
    put_opt_ratio(&mut out, measured.ma20_to_ma60);
    put_opt_ratio(&mut out, measured.close_to_year_high);
    put_opt_ratio(&mut out, measured.relative_strength_20d);
    put_opt_ratio(&mut out, measured.close_to_prior_20d_high);
    put_opt_ratio(&mut out, measured.volume_ratio_5_to_60);
    put_opt_ratio(&mut out, measured.stop_to_close);
    out.finish()
}

pub(crate) struct DecodedSnapshotPayload {
    pub(crate) buy_verdict: BuyRuleVerdict,
    pub(crate) checks: Vec<ConditionCheck>,
    pub(crate) volume: VolumeOutcome,
    pub(crate) stop_state: RuleStopState,
    pub(crate) measurements: RuleMeasurements,
}

fn decode_checks(input: &mut Decoder<'_>) -> rusqlite::Result<Vec<ConditionCheck>> {
    let count = input.next_usize()?;
    let mut checks = Vec::with_capacity(count.min(BuyConditionKind::ALL.len()));
    for _ in 0..count {
        let kind = decode_condition(input.next()?)?;
        let outcome = match input.next()? {
            "met" => ConditionOutcome::Met,
            "unmet" => ConditionOutcome::Unmet,
            "undetermined" => ConditionOutcome::Undetermined(decode_shortfall(input.next()?)?),
            _ => return Err(invalid(())),
        };
        checks.push(ConditionCheck::new(kind, outcome));
    }
    Ok(checks)
}

pub(crate) fn decode_snapshot_payload(raw: &str) -> rusqlite::Result<DecodedSnapshotPayload> {
    let mut input = Decoder::new(raw);
    if !input.take_tag(SNAPSHOT_TAG)? {
        return Err(invalid(()));
    }
    let buy_verdict = match input.next()? {
        "met" => BuyRuleVerdict::Met,
        "unmet" => BuyRuleVerdict::Unmet,
        _ => return Err(invalid(())),
    };
    let checks = decode_checks(&mut input)?;
    let volume = match input.next()? {
        "normal" => VolumeOutcome::Normal,
        "spike" => VolumeOutcome::Spike,
        "undetermined" => VolumeOutcome::Undetermined(decode_shortfall(input.next()?)?),
        _ => return Err(invalid(())),
    };
    let stop_state = match input.next()? {
        "breached" => RuleStopState::Breached,
        "holding" => RuleStopState::Holding,
        "unavailable" => RuleStopState::Unavailable,
        _ => return Err(invalid(())),
    };
    let measurements = RuleMeasurements {
        close_to_ma60: take_opt_ratio(&mut input)?,
        ma20_to_ma60: take_opt_ratio(&mut input)?,
        close_to_year_high: take_opt_ratio(&mut input)?,
        relative_strength_20d: take_opt_ratio(&mut input)?,
        close_to_prior_20d_high: take_opt_ratio(&mut input)?,
        volume_ratio_5_to_60: take_opt_ratio(&mut input)?,
        stop_to_close: take_opt_ratio(&mut input)?,
    };
    input.finish()?;
    Ok(DecodedSnapshotPayload {
        buy_verdict,
        checks,
        volume,
        stop_state,
        measurements,
    })
}

const fn unavailable_code(reason: RuleOutcomeUnavailable) -> &'static str {
    match reason {
        RuleOutcomeUnavailable::MissingBars => "missing_bars",
        RuleOutcomeUnavailable::TradingHalt => "trading_halt",
        RuleOutcomeUnavailable::MissingBenchmark => "missing_benchmark",
        RuleOutcomeUnavailable::PriceDiscontinuity => "price_discontinuity",
    }
}

fn decode_unavailable(code: &str) -> rusqlite::Result<RuleOutcomeUnavailable> {
    match code {
        "missing_bars" => Ok(RuleOutcomeUnavailable::MissingBars),
        "trading_halt" => Ok(RuleOutcomeUnavailable::TradingHalt),
        "missing_benchmark" => Ok(RuleOutcomeUnavailable::MissingBenchmark),
        "price_discontinuity" => Ok(RuleOutcomeUnavailable::PriceDiscontinuity),
        _ => Err(invalid(())),
    }
}

fn encode_outcome_payload(state: StoredRuleOutcomeState) -> (&'static str, String) {
    let mut out = Encoder::new();
    out.push(OUTCOME_TAG);
    match state {
        StoredRuleOutcomeState::Resolved(resolved) => {
            out.push("resolved");
            put_date(&mut out, resolved.entry_date());
            put_date(&mut out, resolved.exit_date());
            out.push(match resolved.entry_basis() {
                RuleOutcomeEntryBasis::NextTradingDayOpen => "next_open",
                RuleOutcomeEntryBasis::OpenAfterRaisedDay => "raised_next_open",
            });
            out.push(match resolved.exit_kind() {
                RuleOutcomeExitKind::Matured => "matured",
                RuleOutcomeExitKind::Delisted => "delisted",
            });
            out.push(&resolved.net_return().as_decimal().to_string());
            out.push(&resolved.benchmark_return().as_decimal().to_string());
            out.push(&resolved.excess_return().as_decimal().to_string());
            out.push(&resolved.mae().as_decimal().to_string());
            ("resolved", out.finish())
        }
        StoredRuleOutcomeState::Unavailable(reason) => {
            out.push("unavailable");
            out.push(unavailable_code(reason));
            ("unavailable", out.finish())
        }
    }
}

pub(crate) fn decode_outcome_payload(
    status: &str,
    raw: &str,
) -> rusqlite::Result<StoredRuleOutcomeState> {
    let mut input = Decoder::new(raw);
    if !input.take_tag(OUTCOME_TAG)? {
        return Err(invalid(()));
    }
    let kind = input.next()?;
    if kind != status {
        return Err(invalid(()));
    }
    let state = match kind {
        "resolved" => {
            let entry_date = take_date(&mut input)?;
            let exit_date = take_date(&mut input)?;
            let entry_basis = match input.next()? {
                "next_open" => RuleOutcomeEntryBasis::NextTradingDayOpen,
                "raised_next_open" => RuleOutcomeEntryBasis::OpenAfterRaisedDay,
                _ => return Err(invalid(())),
            };
            let exit_kind = match input.next()? {
                "matured" => RuleOutcomeExitKind::Matured,
                "delisted" => RuleOutcomeExitKind::Delisted,
                _ => return Err(invalid(())),
            };
            let net_return = take_ratio(&mut input)?;
            let benchmark_return = take_ratio(&mut input)?;
            let excess_return = take_ratio(&mut input)?;
            let mae = take_ratio(&mut input)?;
            StoredRuleOutcomeState::Resolved(ResolvedRuleOutcome::from_parts(
                ResolvedRuleOutcomeParts {
                    entry_date,
                    exit_date,
                    entry_basis,
                    exit_kind,
                    net_return,
                    benchmark_return,
                    excess_return,
                    mae,
                },
            ))
        }
        "unavailable" => StoredRuleOutcomeState::Unavailable(decode_unavailable(input.next()?)?),
        _ => return Err(invalid(())),
    };
    input.finish()?;
    Ok(state)
}

pub(crate) fn decode_timestamp(
    seconds: i64,
    raw_nanos: i64,
    raw_offset: i64,
) -> rusqlite::Result<Timestamp> {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(u32::try_from(raw_nanos).map_err(invalid)?),
        OffsetSeconds::new(i32::try_from(raw_offset).map_err(invalid)?),
    )
    .map_err(invalid)
}

pub(crate) fn decode_horizon(raw: i64) -> rusqlite::Result<OutcomeHorizon> {
    let days = TradingDayCount::try_new(u16::try_from(raw).map_err(invalid)?).map_err(invalid)?;
    OutcomeHorizon::from_days(days).ok_or_else(|| invalid(()))
}

fn decode_snapshot_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RuleSignalSnapshot> {
    let snapshot_id = RuleSignalSnapshotId::try_new(&row.get::<_, String>(0)?).map_err(invalid)?;
    let occurrence_id = match row.get::<_, Option<String>>(1)? {
        Some(raw) => Some(BuySignalOccurrenceId::try_new(&raw).map_err(invalid)?),
        None => None,
    };
    let instrument = InstrumentId::try_new(&row.get::<_, String>(2)?).map_err(invalid)?;
    let market = decode_market(&row.get::<_, String>(3)?)?;
    let symbol = Symbol::try_new(&row.get::<_, String>(4)?).map_err(invalid)?;
    let direction = decode_direction(&row.get::<_, String>(5)?)?;
    let signal_date = CalendarDate::from_parts(
        CalendarYear::new(i32::try_from(row.get::<_, i64>(6)?).map_err(invalid)?),
        MonthNumber::new(u8::try_from(row.get::<_, i64>(7)?).map_err(invalid)?),
        DayNumber::new(u8::try_from(row.get::<_, i64>(8)?).map_err(invalid)?),
    )
    .map_err(invalid)?;
    let raised_at = decode_timestamp(row.get(9)?, row.get(10)?, row.get(11)?)?;
    let rule_version = RuleVersion::try_new(&row.get::<_, String>(12)?).map_err(invalid)?;
    let decoded = decode_snapshot_payload(&row.get::<_, String>(13)?)?;
    Ok(RuleSignalSnapshot::from_parts(RuleSignalSnapshotParts {
        snapshot_id,
        occurrence_id,
        instrument,
        market,
        symbol,
        direction,
        signal_date,
        raised_at,
        rule_version,
        buy_verdict: decoded.buy_verdict,
        checks: decoded.checks,
        volume: decoded.volume,
        stop_state: decoded.stop_state,
        measurements: decoded.measurements,
    }))
}

fn load_pending_snapshots(
    connection: &Connection,
    market: KnownMarket,
) -> rusqlite::Result<Vec<PendingRuleSnapshot>> {
    let mut statement = connection.prepare(sql::SNAPSHOTS_NEEDING_OUTCOME)?;
    let snapshots = statement
        .query_map([market_code(market)], decode_snapshot_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut horizon_stmt = connection.prepare(sql::OUTCOME_HORIZONS_FOR_SNAPSHOT)?;
    let mut pending = Vec::with_capacity(snapshots.len());
    for snapshot in snapshots {
        let recorded = horizon_stmt
            .query_map([snapshot.snapshot_id().as_str()], |row| {
                decode_horizon(row.get(0)?)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let missing_horizons: Vec<OutcomeHorizon> = OutcomeHorizon::ALL
            .into_iter()
            .filter(|horizon| !recorded.contains(horizon))
            .collect();
        if !missing_horizons.is_empty() {
            pending.push(PendingRuleSnapshot {
                snapshot,
                missing_horizons,
            });
        }
    }
    Ok(pending)
}

fn load_outcomes_for(
    connection: &Connection,
    snapshot_id: &str,
) -> rusqlite::Result<Vec<RuleSignalOutcomeRecord>> {
    let mut statement = connection.prepare(sql::OUTCOMES_FOR_SNAPSHOT)?;
    statement
        .query_map([snapshot_id], |row| {
            let id = RuleSignalSnapshotId::try_new(&row.get::<_, String>(0)?).map_err(invalid)?;
            let horizon = decode_horizon(row.get(1)?)?;
            let judged_at = decode_timestamp(row.get(2)?, row.get(3)?, row.get(4)?)?;
            let status: String = row.get(5)?;
            let payload: String = row.get(6)?;
            let state = decode_outcome_payload(&status, &payload)?;
            Ok(RuleSignalOutcomeRecord::new(id, horizon, judged_at, state))
        })?
        .collect()
}

#[derive(Debug)]
pub struct RuleSignalOutcomeStore<'database> {
    database: &'database Database,
}

impl<'database> RuleSignalOutcomeStore<'database> {
    #[must_use]
    pub const fn new(database: &'database Database) -> Self {
        Self { database }
    }

    pub async fn outcomes_for(
        &self,
        snapshot_id: &RuleSignalSnapshotId,
    ) -> Result<Vec<RuleSignalOutcomeRecord>, SystemPortError> {
        let owned = snapshot_id.as_str().to_owned();
        self.database
            .read(move |connection| load_outcomes_for(connection, &owned))
            .await
    }
}

impl RuleSignalSnapshotRepository for RuleSignalOutcomeStore<'_> {
    async fn record_snapshot(
        &self,
        snapshot: &RuleSignalSnapshot,
    ) -> Result<RecordOutcome, SystemPortError> {
        let snapshot_id = snapshot.snapshot_id().as_str().to_owned();
        let occurrence_id = snapshot
            .occurrence_id()
            .map(|value| value.as_str().to_owned());
        let instrument = snapshot.instrument().as_str().to_owned();
        let market = market_code(snapshot.market());
        let symbol = snapshot.symbol().as_str().to_owned();
        let direction = direction_code(snapshot.direction());
        let signal_date = snapshot.signal_date();
        let raised = snapshot.raised_at();
        let rule_version = snapshot.rule_version().as_str().to_owned();
        let payload = encode_snapshot_payload(snapshot);
        self.database
            .write(move |tx| {
                let exists: Option<i64> = tx
                    .query_row(sql::SNAPSHOT_EXISTS, [&snapshot_id], |row| row.get(0))
                    .optional()?;
                if exists.is_some() {
                    return Ok(RecordOutcome::AlreadyRecorded);
                }
                tx.execute(
                    sql::INSERT_SNAPSHOT,
                    params![
                        snapshot_id,
                        occurrence_id,
                        instrument,
                        market,
                        symbol,
                        direction,
                        i64::from(*signal_date.year().as_i32()),
                        i64::from(*signal_date.month().as_u8()),
                        i64::from(*signal_date.day().as_u8()),
                        *raised.utc_seconds().as_i64(),
                        i64::from(*raised.nanosecond().as_u32()),
                        i64::from(*raised.offset_seconds().as_i32()),
                        rule_version,
                        payload
                    ],
                )?;
                Ok(RecordOutcome::Recorded)
            })
            .await
    }

    async fn snapshots_needing_outcome(
        &self,
        market: KnownMarket,
    ) -> Result<Vec<PendingRuleSnapshot>, SystemPortError> {
        self.database
            .read(move |connection| load_pending_snapshots(connection, market))
            .await
    }

    async fn record_outcome(
        &self,
        record: &RuleSignalOutcomeRecord,
    ) -> Result<RecordOutcome, SystemPortError> {
        let snapshot_id = record.snapshot_id().as_str().to_owned();
        let horizon = i64::from(*record.horizon().days().as_u16());
        let judged = record.judged_at();
        let (status, payload) = encode_outcome_payload(record.state());
        self.database
            .write(move |tx| {
                let exists: Option<i64> = tx
                    .query_row(sql::OUTCOME_EXISTS, params![&snapshot_id, horizon], |row| {
                        row.get(0)
                    })
                    .optional()?;
                if exists.is_some() {
                    return Ok(RecordOutcome::AlreadyRecorded);
                }
                tx.execute(
                    sql::INSERT_OUTCOME,
                    params![
                        snapshot_id,
                        horizon,
                        *judged.utc_seconds().as_i64(),
                        i64::from(*judged.nanosecond().as_u32()),
                        i64::from(*judged.offset_seconds().as_i32()),
                        status,
                        payload
                    ],
                )?;
                Ok(RecordOutcome::Recorded)
            })
            .await
    }
}

impl RuleSignalSnapshotRepository for SqliteRepositories {
    async fn record_snapshot(
        &self,
        snapshot: &RuleSignalSnapshot,
    ) -> Result<RecordOutcome, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        RuleSignalOutcomeStore::new(database)
            .record_snapshot(snapshot)
            .await
    }

    async fn snapshots_needing_outcome(
        &self,
        market: KnownMarket,
    ) -> Result<Vec<PendingRuleSnapshot>, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        RuleSignalOutcomeStore::new(database)
            .snapshots_needing_outcome(market)
            .await
    }

    async fn record_outcome(
        &self,
        record: &RuleSignalOutcomeRecord,
    ) -> Result<RecordOutcome, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        RuleSignalOutcomeStore::new(database)
            .record_outcome(record)
            .await
    }
}
