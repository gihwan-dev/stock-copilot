use rust_decimal::Decimal;

use crate::volatility_arithmetic::{quotient_or, saturating_difference};
use crate::{Amount, Price, Ratio, TrailingStopLine, TrailingStopOutcome};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopPosition {
    Above,
    AtOrBelow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopPreview {
    line: TrailingStopLine,
    gap: Ratio,
    position: StopPosition,
}

impl StopPreview {
    #[must_use]
    pub const fn line(&self) -> TrailingStopLine {
        self.line
    }
    #[must_use]
    pub const fn gap(&self) -> Ratio {
        self.gap
    }
    #[must_use]
    pub const fn position(&self) -> StopPosition {
        self.position
    }
}

#[must_use]
pub fn stop_preview(outcome: TrailingStopOutcome, current: Price) -> Option<StopPreview> {
    let line = match outcome {
        TrailingStopOutcome::Breached(found) | TrailingStopOutcome::Holding(found) => found,
        TrailingStopOutcome::Undetermined(_) => return None,
    };
    let stop = line.as_money();
    let now = current.as_money();
    if stop.currency() != now.currency() || stop.amount().as_decimal() <= Decimal::ZERO {
        return None;
    }
    let price = now.amount();
    let gap = quotient_or(
        saturating_difference(price, stop.amount()),
        price,
        Amount::new(Decimal::ZERO),
    );
    let position = if gap.as_decimal() > Decimal::ZERO {
        StopPosition::Above
    } else {
        StopPosition::AtOrBelow
    };
    Some(StopPreview {
        line,
        gap: Ratio::of_amount(gap),
        position,
    })
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{StopPosition, stop_preview};
    use crate::candle::tests::price;
    use crate::{Currency, Money, RuleShortfall, TrailingStopLine, TrailingStopOutcome};

    fn line(text: &str, currency: Currency) -> TrailingStopLine {
        TrailingStopLine::new(price(text, currency).as_money())
    }

    fn money(text: &str) -> Money {
        price(text, Currency::Krw).as_money()
    }

    #[test]
    fn gap_is_the_share_of_current_price_above_the_line() {
        let preview = stop_preview(
            TrailingStopOutcome::Holding(line("90000", Currency::Krw)),
            price("100000", Currency::Krw),
        )
        .expect("미리보기");
        assert_eq!(preview.line().as_money(), money("90000"));
        assert_eq!(preview.gap().as_decimal(), Decimal::new(1, 1));
        assert_eq!(preview.position(), StopPosition::Above);
    }

    #[test]
    fn price_on_or_under_the_line_is_not_above() {
        let equal = stop_preview(
            TrailingStopOutcome::Holding(line("100", Currency::Usd)),
            price("100", Currency::Usd),
        )
        .expect("같음");
        assert_eq!(equal.gap().as_decimal(), Decimal::ZERO);
        assert_eq!(equal.position(), StopPosition::AtOrBelow);
        let under = stop_preview(
            TrailingStopOutcome::Breached(line("100", Currency::Usd)),
            price("80", Currency::Usd),
        )
        .expect("아래");
        assert_eq!(under.gap().as_decimal(), Decimal::new(-25, 2));
        assert_eq!(under.position(), StopPosition::AtOrBelow);
    }

    #[test]
    fn undetermined_mismatched_or_non_positive_lines_have_no_preview() {
        let current = price("100", Currency::Krw);
        assert_eq!(
            stop_preview(
                TrailingStopOutcome::Undetermined(RuleShortfall::InsufficientBars),
                current
            ),
            None
        );
        assert_eq!(
            stop_preview(
                TrailingStopOutcome::Holding(line("90", Currency::Usd)),
                current
            ),
            None
        );
        let zero =
            TrailingStopLine::new(Money::new(crate::Amount::new(Decimal::ZERO), Currency::Krw));
        assert_eq!(
            stop_preview(TrailingStopOutcome::Holding(zero), current),
            None
        );
        let negative = TrailingStopLine::new(Money::new(
            crate::Amount::new(Decimal::new(-5, 0)),
            Currency::Krw,
        ));
        assert_eq!(
            stop_preview(TrailingStopOutcome::Holding(negative), current),
            None
        );
    }
}
