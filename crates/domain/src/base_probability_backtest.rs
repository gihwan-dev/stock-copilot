use crate::calibration_arithmetic::{
    CalibrationNumber, average, average_pair, squared_error, sum, sum_pair,
};
use crate::estimate_outcome::{Touch, touch};
use crate::estimate_outcome_arithmetic::OutcomeBoundaries;
use crate::{
    BaseProbability, Candle, HorizonSelection, RiskAppetite, TradingDayHorizon, Volatility,
    VolatilityError,
};
use rust_decimal::Decimal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CandleCount(usize);

const VOLATILITY_CANDLES: CandleCount = CandleCount(61);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpperEdge {
    Open,
    Closed,
}

fn bins() -> impl Iterator<Item = (BacktestStatistic, BacktestStatistic, UpperEdge)> {
    [20_i64, 22, 24, 26, 28, 30, 32, 34, 36, 38]
        .into_iter()
        .map(|low| {
            let high = low.saturating_add(2);
            (
                BacktestStatistic(Decimal::new(low, 2)),
                BacktestStatistic(Decimal::new(high, 2)),
                if high == 40 {
                    UpperEdge::Closed
                } else {
                    UpperEdge::Open
                },
            )
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BacktestHorizon {
    FewDays,
    WeeksToMonths,
    HalfYearOrMore,
}
impl BacktestHorizon {
    const fn selection(self) -> HorizonSelection {
        match self {
            Self::FewDays => HorizonSelection::FewDays,
            Self::WeeksToMonths => HorizonSelection::WeeksToMonths,
            Self::HalfYearOrMore => HorizonSelection::HalfYearOrMore,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BacktestError {
    Series(VolatilityError),
    Arithmetic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct BacktestCount(usize);
impl std::fmt::Display for BacktestCount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct BacktestStatistic(Decimal);
impl std::fmt::Display for BacktestStatistic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.normalize().fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Hit,
    Stop,
    Ambiguous,
    Expired,
}
impl Outcome {
    const fn observed(self) -> CalibrationNumber {
        match self {
            Self::Hit => CalibrationNumber::ONE,
            Self::Stop | Self::Ambiguous | Self::Expired => CalibrationNumber::ZERO,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Evaluation {
    probability: BaseProbability,
    outcome: Outcome,
}
impl Evaluation {
    fn predicted(self) -> CalibrationNumber {
        CalibrationNumber::new(self.probability.as_decimal())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attempt {
    Evaluated(Evaluation),
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BacktestSummary {
    mean_probability: BacktestStatistic,
    hit_rate: BacktestStatistic,
    brier: BacktestStatistic,
    reference_brier: BacktestStatistic,
    expanding_brier: BacktestStatistic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BinRates {
    mean_probability: BacktestStatistic,
    hit_rate: BacktestStatistic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReliabilityBin {
    lower: BacktestStatistic,
    upper: BacktestStatistic,
    edge: UpperEdge,
    count: BacktestCount,
    rates: Option<BinRates>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseProbabilityBacktest {
    days: CandleCount,
    appetite: RiskAppetite,
    evaluated: BacktestCount,
    skipped: BacktestCount,
    hits: BacktestCount,
    stops: BacktestCount,
    ambiguous: BacktestCount,
    expired: BacktestCount,
    summary: Option<BacktestSummary>,
    bins: Vec<ReliabilityBin>,
}
impl BaseProbabilityBacktest {
    pub fn evaluate(
        candles: &[Candle],
        horizon: BacktestHorizon,
        appetite: RiskAppetite,
    ) -> Result<Self, BacktestError> {
        let trading_days = TradingDayHorizon::from_estimate_policy(horizon.selection()).as_ratio();
        let days = Volatility::validate_series(candles)
            .map_err(BacktestError::Series)
            .and_then(|_series| {
                usize::try_from(trading_days.as_decimal()).or(Err(BacktestError::Arithmetic))
            })?;
        let mut attempts = Vec::new();
        let mut remaining = candles;
        while let Some((history, rest)) = remaining.split_at_checked(VOLATILITY_CANDLES.0)
            && let Some((current, _earlier)) = history.split_last()
            && let Some(future) = rest.get(..days)
            && let Some(next) = remaining.get(days..)
        {
            attempts.push(attempt(history, current, future, trading_days, appetite));
            remaining = next;
        }
        attempts
            .into_iter()
            .collect::<Result<Vec<Attempt>, BacktestError>>()
            .and_then(|list| Tally::of(&list))
            .map(|tally| tally.into_backtest(CandleCount(days), appetite))
    }
}

#[derive(Debug)]
struct Tally {
    evaluations: Vec<Evaluation>,
    skipped: BacktestCount,
    summary: Option<BacktestSummary>,
    bins: Vec<ReliabilityBin>,
}
impl Tally {
    fn of(attempts: &[Attempt]) -> Result<Self, BacktestError> {
        let evaluations: Vec<Evaluation> = attempts
            .iter()
            .filter_map(|attempt| match attempt {
                Attempt::Evaluated(evaluation) => Some(*evaluation),
                Attempt::Skipped => None,
            })
            .collect();
        let skipped = BacktestCount(
            attempts
                .iter()
                .filter(|attempt| **attempt == Attempt::Skipped)
                .count(),
        );
        summarize(&evaluations)
            .and_then(|summary| reliability(&evaluations).map(|bins| (summary, bins)))
            .map(|(summary, bins)| Self {
                evaluations,
                skipped,
                summary,
                bins,
            })
    }
    fn count(&self, outcome: Outcome) -> BacktestCount {
        BacktestCount(
            self.evaluations
                .iter()
                .filter(|evaluation| evaluation.outcome == outcome)
                .count(),
        )
    }
    fn into_backtest(self, days: CandleCount, appetite: RiskAppetite) -> BaseProbabilityBacktest {
        BaseProbabilityBacktest {
            days,
            appetite,
            evaluated: BacktestCount(self.evaluations.len()),
            skipped: self.skipped,
            hits: self.count(Outcome::Hit),
            stops: self.count(Outcome::Stop),
            ambiguous: self.count(Outcome::Ambiguous),
            expired: self.count(Outcome::Expired),
            summary: self.summary,
            bins: self.bins,
        }
    }
}
impl std::fmt::Display for BaseProbabilityBacktest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let appetite = match self.appetite {
            RiskAppetite::Neutral => "neutral",
            RiskAppetite::Conservative => "conservative",
            RiskAppetite::Aggressive => "aggressive",
        };
        writeln!(f, "days={} appetite={appetite}", self.days.0)?;
        writeln!(
            f,
            "evaluated={} skipped={} hit={} stop={} ambiguous={} expired={}",
            self.evaluated, self.skipped, self.hits, self.stops, self.ambiguous, self.expired
        )?;
        match self.summary {
            Some(summary) => writeln!(
                f,
                "mean_p0={} hit_rate={} brier={} fixed_third_brier={} expanding_brier={}",
                summary.mean_probability,
                summary.hit_rate,
                summary.brier,
                summary.reference_brier,
                summary.expanding_brier
            )?,
            None => writeln!(f, "summary=none")?,
        }
        for bin in &self.bins {
            let close = match bin.edge {
                UpperEdge::Open => ')',
                UpperEdge::Closed => ']',
            };
            write!(
                f,
                "bin=[{},{}{} count={}",
                bin.lower, bin.upper, close, bin.count
            )?;
            match bin.rates {
                Some(rates) => writeln!(
                    f,
                    " mean_p0={} hit_rate={}",
                    rates.mean_probability, rates.hit_rate
                )?,
                None => writeln!(f, " mean_p0=- hit_rate=-")?,
            }
        }
        Ok(())
    }
}

fn attempt(
    history: &[Candle],
    current: &Candle,
    future: &[Candle],
    days: crate::Ratio,
    appetite: RiskAppetite,
) -> Result<Attempt, BacktestError> {
    Volatility::calculate(history)
        .map_err(BacktestError::Series)
        .map(|volatility| {
            crate::base_probability::distances(appetite, volatility.daily(), days).map_or(
                Attempt::Skipped,
                |(target, stop, probability)| {
                    let boundaries =
                        OutcomeBoundaries::new(current.values().close(), target, stop, &[]);
                    Attempt::Evaluated(Evaluation {
                        probability,
                        outcome: first_touch(future, &boundaries),
                    })
                },
            )
        })
}

fn first_touch(future: &[Candle], boundaries: &OutcomeBoundaries) -> Outcome {
    future
        .iter()
        .find_map(|candle| match touch(candle, boundaries) {
            Touch::Neither => None,
            Touch::Target => Some(Outcome::Hit),
            Touch::Stop => Some(Outcome::Stop),
            Touch::Both => Some(Outcome::Ambiguous),
        })
        .unwrap_or(Outcome::Expired)
}

fn total(mut values: impl Iterator<Item = CalibrationNumber>) -> Option<CalibrationNumber> {
    values.try_fold(CalibrationNumber::ZERO, sum)
}

fn mean(
    values: impl Iterator<Item = CalibrationNumber>,
    count: CalibrationNumber,
) -> Option<CalibrationNumber> {
    total(values).zip(Some(count)).and_then(average_pair)
}

fn statistic(value: CalibrationNumber) -> BacktestStatistic {
    BacktestStatistic(value.as_decimal())
}

fn bin_rates(evaluations: &[&Evaluation]) -> Option<BinRates> {
    let count = CalibrationNumber::new(Decimal::from(evaluations.len()));
    let predicted = mean(
        evaluations.iter().map(|evaluation| evaluation.predicted()),
        count,
    );
    let observed = mean(
        evaluations
            .iter()
            .map(|evaluation| evaluation.outcome.observed()),
        count,
    );
    predicted
        .zip(observed)
        .map(|(mean_probability, hit_rate)| BinRates {
            mean_probability: statistic(mean_probability),
            hit_rate: statistic(hit_rate),
        })
}

fn rates(evaluations: &[&Evaluation]) -> Result<Option<BinRates>, BacktestError> {
    if evaluations.is_empty() {
        return Ok(None);
    }
    bin_rates(evaluations)
        .map(Some)
        .ok_or(BacktestError::Arithmetic)
}

fn brier(
    evaluations: &[Evaluation],
    forecast: impl Fn(Evaluation) -> CalibrationNumber,
) -> Option<BacktestStatistic> {
    let count = CalibrationNumber::new(Decimal::from(evaluations.len()));
    evaluations
        .iter()
        .try_fold(CalibrationNumber::ZERO, |acc, value| {
            squared_error(forecast(*value), value.outcome.observed())
                .map(|error| (acc, error))
                .and_then(sum_pair)
        })
        .zip(Some(count))
        .and_then(average_pair)
        .map(statistic)
}

fn one_third() -> Option<CalibrationNumber> {
    average(
        CalibrationNumber::ONE,
        CalibrationNumber::new(Decimal::from(3_u8)),
    )
}

#[derive(Debug, Clone, Copy)]
struct ExpandingTally {
    count: CalibrationNumber,
    hits: CalibrationNumber,
    squared_errors: CalibrationNumber,
}
impl ExpandingTally {
    const EMPTY: Self = Self {
        count: CalibrationNumber::ZERO,
        hits: CalibrationNumber::ZERO,
        squared_errors: CalibrationNumber::ZERO,
    };
    fn forecast(self, initial: CalibrationNumber) -> Option<CalibrationNumber> {
        if self.count == CalibrationNumber::ZERO {
            Some(initial)
        } else {
            average(self.hits, self.count)
        }
    }
    fn scored(self, initial: CalibrationNumber, outcome: Outcome) -> Option<Self> {
        let observed = outcome.observed();
        let errors = self
            .forecast(initial)
            .and_then(|predicted| squared_error(predicted, observed))
            .and_then(|error| sum(self.squared_errors, error));
        let hit_total = sum(self.hits, observed);
        let seen = sum(self.count, CalibrationNumber::ONE);
        errors
            .zip(hit_total)
            .zip(seen)
            .map(|((squared_errors, hits), count)| Self {
                count,
                hits,
                squared_errors,
            })
    }
    const fn totals(self) -> (CalibrationNumber, CalibrationNumber) {
        (self.squared_errors, self.count)
    }
}

fn historical_brier(
    mut outcomes: impl Iterator<Item = Outcome>,
    initial: CalibrationNumber,
) -> Option<BacktestStatistic> {
    outcomes
        .try_fold(ExpandingTally::EMPTY, |tally, outcome| {
            tally.scored(initial, outcome)
        })
        .map(ExpandingTally::totals)
        .and_then(average_pair)
        .map(statistic)
}

fn summarize(evaluations: &[Evaluation]) -> Result<Option<BacktestSummary>, BacktestError> {
    if evaluations.is_empty() {
        return Ok(None);
    }
    let references: Vec<&Evaluation> = evaluations.iter().collect();
    let third = one_third();
    let predicted = brier(evaluations, Evaluation::predicted);
    let reference = third.and_then(|value| brier(evaluations, |_| value));
    let expanding = third
        .and_then(|value| historical_brier(evaluations.iter().map(|item| item.outcome), value));
    bin_rates(&references)
        .zip(predicted)
        .zip(reference)
        .zip(expanding)
        .map(|(((rates, brier), reference_brier), expanding_brier)| {
            Some(BacktestSummary {
                mean_probability: rates.mean_probability,
                hit_rate: rates.hit_rate,
                brier,
                reference_brier,
                expanding_brier,
            })
        })
        .ok_or(BacktestError::Arithmetic)
}

fn reliability(evaluations: &[Evaluation]) -> Result<Vec<ReliabilityBin>, BacktestError> {
    bins()
        .map(|(lower, upper, edge)| {
            let admitted: &[std::cmp::Ordering] = match edge {
                UpperEdge::Open => &[std::cmp::Ordering::Less],
                UpperEdge::Closed => &[std::cmp::Ordering::Less, std::cmp::Ordering::Equal],
            };
            let members: Vec<&Evaluation> = evaluations
                .iter()
                .filter(|evaluation| {
                    let value = evaluation.probability.as_decimal();
                    value >= lower.0 && admitted.contains(&value.cmp(&upper.0))
                })
                .collect();
            rates(&members).map(|rates| ReliabilityBin {
                lower,
                upper,
                edge,
                count: BacktestCount(members.len()),
                rates,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
