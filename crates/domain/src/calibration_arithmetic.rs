use rust_decimal::{Decimal, RoundingStrategy};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CalibrationNumber(Decimal);
impl CalibrationNumber {
    pub(crate) const ZERO: Self = Self(Decimal::ZERO);
    pub(crate) const ONE: Self = Self(Decimal::ONE);
    pub(crate) const fn new(value: Decimal) -> Self {
        Self(value)
    }
    pub(crate) const fn as_decimal(&self) -> Decimal {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CalibrationSample {
    pub(crate) predicted: CalibrationNumber,
    pub(crate) observed: CalibrationNumber,
}

fn mean(
    mut values: impl Iterator<Item = CalibrationNumber>,
    count: CalibrationNumber,
) -> Option<CalibrationNumber> {
    values
        .try_fold(CalibrationNumber::ZERO, sum)
        .and_then(|total| total.0.checked_div(count.0))
        .map(CalibrationNumber)
}

fn clamp_unit(value: CalibrationNumber) -> CalibrationNumber {
    CalibrationNumber(value.0.clamp(Decimal::ZERO, Decimal::ONE))
}

fn count_of(samples: &[CalibrationSample]) -> Option<CalibrationNumber> {
    samples
        .iter()
        .try_fold(CalibrationNumber::ZERO, |count, _sample| {
            sum(count, CalibrationNumber::ONE)
        })
}

fn accumulate(
    (spread, covariance, dx, dy): (
        CalibrationNumber,
        CalibrationNumber,
        CalibrationNumber,
        CalibrationNumber,
    ),
) -> Option<(CalibrationNumber, CalibrationNumber)> {
    let square =
        dx.0.checked_mul(dx.0)
            .and_then(|value| spread.0.checked_add(value));
    let product =
        dx.0.checked_mul(dy.0)
            .and_then(|value| covariance.0.checked_add(value));
    square.zip(product).map(|(next_spread, next_covariance)| {
        (
            CalibrationNumber(next_spread),
            CalibrationNumber(next_covariance),
        )
    })
}

fn deviations(
    samples: &[CalibrationSample],
    mean_predicted: CalibrationNumber,
    mean_observed: CalibrationNumber,
) -> Option<(CalibrationNumber, CalibrationNumber)> {
    samples.iter().try_fold(
        (CalibrationNumber::ZERO, CalibrationNumber::ZERO),
        |(spread, covariance), sample| {
            sample
                .predicted
                .0
                .checked_sub(mean_predicted.0)
                .zip(sample.observed.0.checked_sub(mean_observed.0))
                .map(|(dx, dy)| {
                    (
                        spread,
                        covariance,
                        CalibrationNumber(dx),
                        CalibrationNumber(dy),
                    )
                })
                .and_then(accumulate)
        },
    )
}

fn slope(spread: CalibrationNumber, covariance: CalibrationNumber) -> Option<CalibrationNumber> {
    if spread.0.is_zero() {
        Some(CalibrationNumber::ZERO)
    } else {
        average(covariance, spread)
    }
}

fn fitted(
    slope: CalibrationNumber,
    predicted: CalibrationNumber,
    mean_predicted: CalibrationNumber,
    mean_observed: CalibrationNumber,
) -> Option<CalibrationNumber> {
    predicted
        .0
        .checked_sub(mean_predicted.0)
        .and_then(|gap| slope.0.checked_mul(gap))
        .and_then(|lift| mean_observed.0.checked_add(lift))
        .map(|value| clamp_unit(CalibrationNumber(value)))
}

fn shrunk(
    count: CalibrationNumber,
    fitted: CalibrationNumber,
    strength: CalibrationNumber,
    base: CalibrationNumber,
) -> Option<CalibrationNumber> {
    let weighted = count
        .0
        .checked_mul(fitted.0)
        .zip(strength.0.checked_mul(base.0))
        .and_then(|(observed, prior)| observed.checked_add(prior))
        .map(CalibrationNumber);
    weighted.zip(sum(count, strength)).and_then(average_pair)
}

pub(crate) fn recalibrated(
    samples: &[CalibrationSample],
    predicted: CalibrationNumber,
    base: CalibrationNumber,
    strength: CalibrationNumber,
) -> Option<CalibrationNumber> {
    if samples.is_empty() {
        return Some(base);
    }
    let count = count_of(samples);
    let means = count.and_then(|total| {
        mean(samples.iter().map(|sample| sample.predicted), total)
            .zip(mean(samples.iter().map(|sample| sample.observed), total))
    });
    let line = means
        .and_then(|(mean_predicted, mean_observed)| {
            deviations(samples, mean_predicted, mean_observed)
        })
        .and_then(|(spread, covariance)| slope(spread, covariance));
    let fit = means
        .zip(line)
        .and_then(|((mean_predicted, mean_observed), value)| {
            fitted(value, predicted, mean_predicted, mean_observed)
        });
    count
        .zip(fit)
        .and_then(|(total, value)| shrunk(total, value, strength, base))
        .map(|value| {
            CalibrationNumber(
                clamp_unit(value)
                    .0
                    .round_dp_with_strategy(6, RoundingStrategy::MidpointNearestEven),
            )
        })
}

pub(crate) fn squared_error(
    probability: CalibrationNumber,
    observed: CalibrationNumber,
) -> Option<CalibrationNumber> {
    probability
        .0
        .checked_sub(observed.0)
        .and_then(|gap| gap.checked_mul(gap))
        .map(CalibrationNumber)
}

pub(crate) fn sum(left: CalibrationNumber, right: CalibrationNumber) -> Option<CalibrationNumber> {
    left.0.checked_add(right.0).map(CalibrationNumber)
}

pub(crate) fn sum_pair(
    (left, right): (CalibrationNumber, CalibrationNumber),
) -> Option<CalibrationNumber> {
    sum(left, right)
}

pub(crate) fn average_pair(
    (total, count): (CalibrationNumber, CalibrationNumber),
) -> Option<CalibrationNumber> {
    average(total, count)
}

pub(crate) fn average(
    total: CalibrationNumber,
    count: CalibrationNumber,
) -> Option<CalibrationNumber> {
    total.0.checked_div(count.0).map(CalibrationNumber)
}
