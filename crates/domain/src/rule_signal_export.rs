use std::cmp::Ordering;
use std::fmt::Write;

use crate::{
    BuyConditionKind, BuyRuleVerdict, CalendarDate, ConditionCheck, ConditionOutcome, KnownMarket,
    OutcomeHorizon, Ratio, ResolvedRuleOutcome, RuleMeasurements, RuleOutcomeEntryBasis,
    RuleOutcomeExitKind, RuleOutcomeUnavailable, RuleResponseGroup, RuleShortfall,
    RuleSignalDirection, RuleSignalSnapshot, RuleStopState, RuleVersion, SignalResponseKind,
    StoredRuleOutcomeState, Symbol, Timestamp, VolumeOutcome,
};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleSignalExportSchema {
    V1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleSignalKind {
    B1,
    S2,
}

impl RuleSignalKind {
    #[must_use]
    pub const fn from_direction(direction: RuleSignalDirection) -> Self {
        match direction {
            RuleSignalDirection::Buy => Self::B1,
            RuleSignalDirection::Sell => Self::S2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportHorizonOutcome {
    Pending,
    Resolved(ResolvedRuleOutcome),
    Unavailable(RuleOutcomeUnavailable),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleSignalExportHorizon {
    horizon: OutcomeHorizon,
    outcome: ExportHorizonOutcome,
}

impl RuleSignalExportHorizon {
    #[must_use]
    pub const fn new(horizon: OutcomeHorizon, outcome: ExportHorizonOutcome) -> Self {
        Self { horizon, outcome }
    }

    #[must_use]
    pub const fn horizon(self) -> OutcomeHorizon {
        self.horizon
    }

    #[must_use]
    pub const fn outcome(self) -> ExportHorizonOutcome {
        self.outcome
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalExportEvidenceParts {
    pub buy_verdict: BuyRuleVerdict,
    pub checks: Vec<ConditionCheck>,
    pub volume: VolumeOutcome,
    pub stop_state: RuleStopState,
    pub measurements: RuleMeasurements,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalExportEvidence {
    buy_verdict: BuyRuleVerdict,
    checks: Vec<ConditionCheck>,
    volume: VolumeOutcome,
    stop_state: RuleStopState,
    measurements: RuleMeasurements,
}

impl RuleSignalExportEvidence {
    #[must_use]
    pub fn from_parts(parts: RuleSignalExportEvidenceParts) -> Self {
        Self {
            buy_verdict: parts.buy_verdict,
            checks: parts.checks,
            volume: parts.volume,
            stop_state: parts.stop_state,
            measurements: parts.measurements,
        }
    }

    #[must_use]
    pub const fn buy_verdict(&self) -> BuyRuleVerdict {
        self.buy_verdict
    }

    #[must_use]
    pub fn checks(&self) -> &[ConditionCheck] {
        &self.checks
    }

    #[must_use]
    pub const fn volume(&self) -> VolumeOutcome {
        self.volume
    }

    #[must_use]
    pub const fn stop_state(&self) -> RuleStopState {
        self.stop_state
    }

    #[must_use]
    pub const fn measurements(&self) -> RuleMeasurements {
        self.measurements
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalExportEntryParts {
    pub symbol: Symbol,
    pub market: KnownMarket,
    pub signal_kind: RuleSignalKind,
    pub rule_version: RuleVersion,
    pub signal_date: CalendarDate,
    pub raised_at: Timestamp,
    pub evidence: RuleSignalExportEvidence,
    pub response: RuleResponseGroup,
    pub outcomes: [RuleSignalExportHorizon; 3],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalExportEntry {
    symbol: Symbol,
    market: KnownMarket,
    signal_kind: RuleSignalKind,
    rule_version: RuleVersion,
    signal_date: CalendarDate,
    raised_at: Timestamp,
    evidence: RuleSignalExportEvidence,
    response: RuleResponseGroup,
    outcomes: [RuleSignalExportHorizon; 3],
}

fn response_group(response: Option<SignalResponseKind>) -> RuleResponseGroup {
    match response {
        Some(SignalResponseKind::Executed) => RuleResponseGroup::Executed,
        Some(SignalResponseKind::Skipped) => RuleResponseGroup::Skipped,
        None => RuleResponseGroup::Unanswered,
    }
}

fn horizon_outcome(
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

impl RuleSignalExportEntry {
    #[must_use]
    pub fn from_parts(parts: RuleSignalExportEntryParts) -> Self {
        Self {
            symbol: parts.symbol,
            market: parts.market,
            signal_kind: parts.signal_kind,
            rule_version: parts.rule_version,
            signal_date: parts.signal_date,
            raised_at: parts.raised_at,
            evidence: parts.evidence,
            response: parts.response,
            outcomes: parts.outcomes,
        }
    }

    #[must_use]
    pub fn from_snapshot(
        snapshot: &RuleSignalSnapshot,
        response: Option<SignalResponseKind>,
        outcomes: &[(OutcomeHorizon, StoredRuleOutcomeState)],
    ) -> Self {
        Self {
            symbol: snapshot.symbol().clone(),
            market: snapshot.market(),
            signal_kind: RuleSignalKind::from_direction(snapshot.direction()),
            rule_version: snapshot.rule_version().clone(),
            signal_date: snapshot.signal_date(),
            raised_at: snapshot.raised_at(),
            evidence: RuleSignalExportEvidence::from_parts(RuleSignalExportEvidenceParts {
                buy_verdict: snapshot.buy_verdict(),
                checks: snapshot.checks().to_vec(),
                volume: snapshot.volume(),
                stop_state: snapshot.stop_state(),
                measurements: snapshot.measurements(),
            }),
            response: response_group(response),
            outcomes: [
                horizon_outcome(OutcomeHorizon::Five, outcomes),
                horizon_outcome(OutcomeHorizon::Twenty, outcomes),
                horizon_outcome(OutcomeHorizon::Sixty, outcomes),
            ],
        }
    }

    #[must_use]
    pub const fn symbol(&self) -> &Symbol {
        &self.symbol
    }

    #[must_use]
    pub const fn market(&self) -> KnownMarket {
        self.market
    }

    #[must_use]
    pub const fn signal_kind(&self) -> RuleSignalKind {
        self.signal_kind
    }

    #[must_use]
    pub const fn rule_version(&self) -> &RuleVersion {
        &self.rule_version
    }

    #[must_use]
    pub const fn signal_date(&self) -> CalendarDate {
        self.signal_date
    }

    #[must_use]
    pub const fn raised_at(&self) -> Timestamp {
        self.raised_at
    }

    #[must_use]
    pub const fn evidence(&self) -> &RuleSignalExportEvidence {
        &self.evidence
    }

    #[must_use]
    pub const fn response(&self) -> RuleResponseGroup {
        self.response
    }

    #[must_use]
    pub const fn outcomes(&self) -> &[RuleSignalExportHorizon; 3] {
        &self.outcomes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuleSignalExportCount(usize);

impl RuleSignalExportCount {
    #[must_use]
    pub const fn new(count: usize) -> Self {
        Self(count)
    }

    #[must_use]
    pub const fn as_usize(&self) -> &usize {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalExportJson(String);

impl RuleSignalExportJson {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalExportBundle {
    schema_version: RuleSignalExportSchema,
    generated_at: Timestamp,
    entries: Vec<RuleSignalExportEntry>,
}

fn compare_entries(left: &RuleSignalExportEntry, right: &RuleSignalExportEntry) -> Ordering {
    left.raised_at
        .cmp(&right.raised_at)
        .then_with(|| left.signal_date.cmp(&right.signal_date))
        .then_with(|| left.market.cmp(&right.market))
        .then_with(|| left.symbol.cmp(&right.symbol))
        .then_with(|| left.signal_kind.cmp(&right.signal_kind))
        .then_with(|| left.rule_version.cmp(&right.rule_version))
}

impl RuleSignalExportBundle {
    #[must_use]
    pub fn new(generated_at: Timestamp, mut entries: Vec<RuleSignalExportEntry>) -> Self {
        entries.sort_by(compare_entries);
        Self {
            schema_version: RuleSignalExportSchema::V1,
            generated_at,
            entries,
        }
    }

    #[must_use]
    pub const fn schema_version(&self) -> RuleSignalExportSchema {
        self.schema_version
    }

    #[must_use]
    pub const fn generated_at(&self) -> Timestamp {
        self.generated_at
    }

    #[must_use]
    pub fn entries(&self) -> &[RuleSignalExportEntry] {
        &self.entries
    }

    #[must_use]
    pub fn entry_count(&self) -> RuleSignalExportCount {
        RuleSignalExportCount::new(self.entries.len())
    }

    #[must_use]
    pub fn to_json(&self) -> RuleSignalExportJson {
        let mut writer = JsonWriter::empty();
        writer.bundle(self);
        writer.finish()
    }
}

fn stock_return_for_kind(signal_kind: RuleSignalKind, net_return: Ratio) -> Ratio {
    match signal_kind {
        RuleSignalKind::B1 => net_return,
        RuleSignalKind::S2 => {
            let mut decimal = net_return.as_decimal();
            decimal.set_sign_negative(!decimal.is_zero() && !decimal.is_sign_negative());
            Ratio::new(decimal)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Separator {
    First,
    Next,
}

#[derive(Debug)]
struct JsonWriter(String);

impl JsonWriter {
    fn empty() -> Self {
        Self(String::new())
    }

    fn finish(self) -> RuleSignalExportJson {
        RuleSignalExportJson(self.0)
    }

    fn schema(&mut self, version: RuleSignalExportSchema) {
        match version {
            RuleSignalExportSchema::V1 => self.0.push_str("\"rule-signal-export-v1\""),
        }
    }

    fn market(&mut self, market: KnownMarket) {
        match market {
            KnownMarket::Kr => self.0.push_str("\"kr\""),
            KnownMarket::Us => self.0.push_str("\"us\""),
        }
    }

    fn signal_kind(&mut self, kind: RuleSignalKind) {
        match kind {
            RuleSignalKind::B1 => self.0.push_str("\"B1\""),
            RuleSignalKind::S2 => self.0.push_str("\"S2\""),
        }
    }

    fn buy_verdict(&mut self, verdict: BuyRuleVerdict) {
        match verdict {
            BuyRuleVerdict::Met => self.0.push_str("\"met\""),
            BuyRuleVerdict::Unmet => self.0.push_str("\"unmet\""),
        }
    }

    fn condition_kind(&mut self, kind: BuyConditionKind) {
        match kind {
            BuyConditionKind::CloseAboveLongAverage => {
                self.0.push_str("\"close_above_long_average\"");
            }
            BuyConditionKind::ShortAverageAboveLong => {
                self.0.push_str("\"short_average_above_long\"");
            }
            BuyConditionKind::NearYearHigh => self.0.push_str("\"near_year_high\""),
            BuyConditionKind::IndexOutperformance => self.0.push_str("\"index_outperformance\""),
            BuyConditionKind::SqueezeBreakout => self.0.push_str("\"squeeze_breakout\""),
            BuyConditionKind::NoRiskDisclosure => self.0.push_str("\"no_risk_disclosure\""),
        }
    }

    fn shortfall(&mut self, shortfall: RuleShortfall) {
        match shortfall {
            RuleShortfall::InsufficientBars => self.0.push_str("\"insufficient_bars\""),
            RuleShortfall::MissingBenchmark => self.0.push_str("\"missing_benchmark\""),
            RuleShortfall::StaleBenchmark => self.0.push_str("\"stale_benchmark\""),
            RuleShortfall::UnorderedBars => self.0.push_str("\"unordered_bars\""),
            RuleShortfall::CurrencyMismatch => self.0.push_str("\"currency_mismatch\""),
            RuleShortfall::ImplausibleBars => self.0.push_str("\"implausible_bars\""),
        }
    }

    fn condition_check(&mut self, check: ConditionCheck) {
        self.0.push_str("{\"kind\":");
        self.condition_kind(check.kind());
        match check.outcome() {
            ConditionOutcome::Met => self.0.push_str(",\"outcome\":\"met\",\"shortfall\":null}"),
            ConditionOutcome::Unmet => {
                self.0
                    .push_str(",\"outcome\":\"unmet\",\"shortfall\":null}");
            }
            ConditionOutcome::Undetermined(shortfall) => {
                self.0
                    .push_str(",\"outcome\":\"undetermined\",\"shortfall\":");
                self.shortfall(shortfall);
                self.0.push('}');
            }
        }
    }

    fn volume(&mut self, volume: VolumeOutcome) {
        match volume {
            VolumeOutcome::Normal => self
                .0
                .push_str("{\"status\":\"normal\",\"shortfall\":null}"),
            VolumeOutcome::Spike => self.0.push_str("{\"status\":\"spike\",\"shortfall\":null}"),
            VolumeOutcome::Undetermined(shortfall) => {
                self.0
                    .push_str("{\"status\":\"undetermined\",\"shortfall\":");
                self.shortfall(shortfall);
                self.0.push('}');
            }
        }
    }

    fn stop_state(&mut self, stop: RuleStopState) {
        match stop {
            RuleStopState::Breached => self.0.push_str("\"breached\""),
            RuleStopState::Holding => self.0.push_str("\"holding\""),
            RuleStopState::Unavailable => self.0.push_str("\"unavailable\""),
        }
    }

    fn opt_ratio(&mut self, ratio: Option<Ratio>) {
        match ratio {
            Some(value) => {
                self.0.push('"');
                self.0.push_str(&value.as_decimal().to_string());
                self.0.push('"');
            }
            None => self.0.push_str("null"),
        }
    }

    fn measurements(&mut self, value: RuleMeasurements) {
        self.0.push_str("{\"close_to_ma60\":");
        self.opt_ratio(value.close_to_ma60);
        self.0.push_str(",\"ma20_to_ma60\":");
        self.opt_ratio(value.ma20_to_ma60);
        self.0.push_str(",\"close_to_year_high\":");
        self.opt_ratio(value.close_to_year_high);
        self.0.push_str(",\"relative_strength_20d\":");
        self.opt_ratio(value.relative_strength_20d);
        self.0.push_str(",\"close_to_prior_20d_high\":");
        self.opt_ratio(value.close_to_prior_20d_high);
        self.0.push_str(",\"volume_ratio_5_to_60\":");
        self.opt_ratio(value.volume_ratio_5_to_60);
        self.0.push_str(",\"stop_to_close\":");
        self.opt_ratio(value.stop_to_close);
        self.0.push('}');
    }

    fn response(&mut self, group: RuleResponseGroup) {
        match group {
            RuleResponseGroup::Executed => self.0.push_str("\"executed\""),
            RuleResponseGroup::Skipped => self.0.push_str("\"skipped\""),
            RuleResponseGroup::Unanswered => self.0.push_str("\"unanswered\""),
        }
    }

    fn entry_basis(&mut self, basis: RuleOutcomeEntryBasis) {
        match basis {
            RuleOutcomeEntryBasis::NextTradingDayOpen => {
                self.0.push_str("\"next_trading_day_open\"");
            }
            RuleOutcomeEntryBasis::OpenAfterRaisedDay => {
                self.0.push_str("\"open_after_raised_day\"");
            }
        }
    }

    fn exit_kind(&mut self, kind: RuleOutcomeExitKind) {
        match kind {
            RuleOutcomeExitKind::Matured => self.0.push_str("\"matured\""),
            RuleOutcomeExitKind::Delisted => self.0.push_str("\"delisted\""),
        }
    }

    fn unavailable(&mut self, reason: RuleOutcomeUnavailable) {
        match reason {
            RuleOutcomeUnavailable::MissingBars => self.0.push_str("\"missing_bars\""),
            RuleOutcomeUnavailable::TradingHalt => self.0.push_str("\"trading_halt\""),
            RuleOutcomeUnavailable::MissingBenchmark => self.0.push_str("\"missing_benchmark\""),
            RuleOutcomeUnavailable::PriceDiscontinuity => {
                self.0.push_str("\"price_discontinuity\"");
            }
        }
    }

    fn date(&mut self, date: CalendarDate) {
        let _written = write!(
            self.0,
            "\"{:04}-{:02}-{:02}\"",
            *date.year().as_i32(),
            *date.month().as_u8(),
            *date.day().as_u8(),
        );
    }

    fn timestamp(&mut self, at: Timestamp) {
        let date = at.offset_calendar_date();
        let local = at
            .utc_seconds()
            .as_i64()
            .saturating_add(i64::from(*at.offset_seconds().as_i32()));
        let of_day = local.rem_euclid(86_400_i64);
        let hour = of_day.div_euclid(3_600_i64);
        let minute = of_day.rem_euclid(3_600_i64).div_euclid(60_i64);
        let second = of_day.rem_euclid(60_i64);
        let offset = *at.offset_seconds().as_i32();
        let zone = match offset.cmp(&0_i32) {
            Ordering::Equal => String::from("Z"),
            Ordering::Greater => {
                let abs = offset.unsigned_abs();
                format!(
                    "+{:02}:{:02}",
                    abs.div_euclid(3_600_u32),
                    abs.rem_euclid(3_600_u32).div_euclid(60_u32),
                )
            }
            Ordering::Less => {
                let abs = offset.unsigned_abs();
                format!(
                    "-{:02}:{:02}",
                    abs.div_euclid(3_600_u32),
                    abs.rem_euclid(3_600_u32).div_euclid(60_u32),
                )
            }
        };
        let _written = write!(
            self.0,
            "\"{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{zone}\"",
            *date.year().as_i32(),
            *date.month().as_u8(),
            *date.day().as_u8(),
            hour,
            minute,
            second,
        );
    }

    fn horizon_key(&mut self, horizon: OutcomeHorizon) {
        match horizon {
            OutcomeHorizon::Five => self.0.push_str("\"5\":"),
            OutcomeHorizon::Twenty => self.0.push_str("\"20\":"),
            OutcomeHorizon::Sixty => self.0.push_str("\"60\":"),
        }
    }

    fn outcome(&mut self, signal_kind: RuleSignalKind, outcome: ExportHorizonOutcome) {
        match outcome {
            ExportHorizonOutcome::Pending => {
                self.0.push_str(
                    "{\"status\":\"pending\",\"unavailable_reason\":null,\"entry_date\":null,\"exit_date\":null,\"entry_basis\":null,\"exit_kind\":null,\"stock_return\":null,\"benchmark_return\":null,\"excess_return\":null,\"mae\":null}",
                );
            }
            ExportHorizonOutcome::Unavailable(reason) => {
                self.0
                    .push_str("{\"status\":\"unavailable\",\"unavailable_reason\":");
                self.unavailable(reason);
                self.0.push_str(
                    ",\"entry_date\":null,\"exit_date\":null,\"entry_basis\":null,\"exit_kind\":null,\"stock_return\":null,\"benchmark_return\":null,\"excess_return\":null,\"mae\":null}",
                );
            }
            ExportHorizonOutcome::Resolved(resolved) => {
                self.0.push_str(
                    "{\"status\":\"resolved\",\"unavailable_reason\":null,\"entry_date\":",
                );
                self.date(resolved.entry_date());
                self.0.push_str(",\"exit_date\":");
                self.date(resolved.exit_date());
                self.0.push_str(",\"entry_basis\":");
                self.entry_basis(resolved.entry_basis());
                self.0.push_str(",\"exit_kind\":");
                self.exit_kind(resolved.exit_kind());
                self.0.push_str(",\"stock_return\":");
                self.opt_ratio(Some(stock_return_for_kind(
                    signal_kind,
                    resolved.net_return(),
                )));
                self.0.push_str(",\"benchmark_return\":");
                self.opt_ratio(Some(resolved.benchmark_return()));
                self.0.push_str(",\"excess_return\":");
                self.opt_ratio(Some(resolved.excess_return()));
                self.0.push_str(",\"mae\":");
                self.opt_ratio(Some(resolved.mae()));
                self.0.push('}');
            }
        }
    }

    fn evidence(&mut self, evidence: &RuleSignalExportEvidence) {
        self.0.push_str("{\"buy_verdict\":");
        self.buy_verdict(evidence.buy_verdict());
        self.0.push_str(",\"checks\":[");
        let mut sep = Separator::First;
        for check in evidence.checks() {
            match sep {
                Separator::First => sep = Separator::Next,
                Separator::Next => self.0.push(','),
            }
            self.condition_check(*check);
        }
        self.0.push_str("],\"volume\":");
        self.volume(evidence.volume());
        self.0.push_str(",\"stop_state\":");
        self.stop_state(evidence.stop_state());
        self.0.push_str(",\"measurements\":");
        self.measurements(evidence.measurements());
        self.0.push('}');
    }

    fn entry(&mut self, entry: &RuleSignalExportEntry) {
        self.0.push_str("{\"symbol\":\"");
        self.0.push_str(entry.symbol().as_str());
        self.0.push_str("\",\"market\":");
        self.market(entry.market());
        self.0.push_str(",\"signal_kind\":");
        self.signal_kind(entry.signal_kind());
        self.0.push_str(",\"rule_version\":\"");
        self.0.push_str(entry.rule_version().as_str());
        self.0.push_str("\",\"signal_date\":");
        self.date(entry.signal_date());
        self.0.push_str(",\"raised_at\":");
        self.timestamp(entry.raised_at());
        self.0.push_str(",\"evidence\":");
        self.evidence(entry.evidence());
        self.0.push_str(",\"response\":");
        self.response(entry.response());
        self.0.push_str(",\"outcomes\":{");
        let mut sep = Separator::First;
        for horizon in entry.outcomes() {
            match sep {
                Separator::First => sep = Separator::Next,
                Separator::Next => self.0.push(','),
            }
            self.horizon_key(horizon.horizon());
            self.outcome(entry.signal_kind(), horizon.outcome());
        }
        self.0.push_str("}}");
    }

    fn bundle(&mut self, bundle: &RuleSignalExportBundle) {
        self.0.push_str("{\"schema_version\":");
        self.schema(bundle.schema_version());
        self.0.push_str(",\"generated_at\":");
        self.timestamp(bundle.generated_at());
        let _written = write!(
            self.0,
            ",\"entry_count\":{},\"entries\":[",
            bundle.entry_count().as_usize()
        );
        let mut sep = Separator::First;
        for entry in bundle.entries() {
            match sep {
                Separator::First => sep = Separator::Next,
                Separator::Next => self.0.push(','),
            }
            self.entry(entry);
        }
        self.0.push_str("]}\n");
    }
}
