use rust_decimal::Decimal;

use crate::{Amount, MoneyError, NumericError, NumericInput};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ratio(Decimal);

impl Ratio {
    #[must_use]
    pub(crate) fn new(value: Decimal) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn of_amount(amount: Amount) -> Self {
        Self::new(amount.as_decimal())
    }

    pub fn parse(input: &NumericInput) -> Result<Self, NumericError> {
        input
            .parse_amount()
            .map(|amount| Self::new(amount.as_decimal()))
    }

    pub fn checked_add(&self, other: &Self) -> Result<Self, MoneyError> {
        crate::exact_arithmetic::add(Amount::new(self.0), Amount::new(other.0))
            .map(|amount| Self::new(amount.as_decimal()))
    }

    pub fn checked_sub(&self, other: &Self) -> Result<Self, MoneyError> {
        crate::exact_arithmetic::subtract(Amount::new(self.0), Amount::new(other.0))
            .map(|amount| Self::new(amount.as_decimal()))
    }

    #[must_use]
    pub fn relative_change_from(self, previous: Self) -> Option<Self> {
        if previous.0 <= Decimal::ZERO {
            return None;
        }
        let delta = self.0.checked_sub(previous.0)?;
        delta.checked_div(previous.0).map(Self::new)
    }

    #[must_use]
    pub fn as_decimal(&self) -> Decimal {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use crate::{NumericInput, Ratio};
    use rust_decimal::Decimal;

    #[test]
    fn ratio_is_a_signed_decimal_fraction_not_a_probability() {
        for (text, expected) in [
            ("-79228162514264337593543950335", Decimal::MIN),
            ("-1.5", Decimal::new(-15, 1)),
            ("-0", Decimal::ZERO),
            ("1", Decimal::ONE),
            ("1.5", Decimal::new(15, 1)),
            ("0.1516", Decimal::new(1516, 4)),
            ("79228162514264337593543950335", Decimal::MAX),
        ] {
            assert_eq!(
                Ratio::parse(&NumericInput::try_new(text).expect("길이"))
                    .expect("비율")
                    .as_decimal(),
                expected
            );
        }
    }

    #[test]
    fn relative_change_from_computes_signed_fraction_and_rejects_non_positive_base() {
        let parse =
            |text: &str| Ratio::parse(&NumericInput::try_new(text).expect("입력")).expect("비율");
        assert_eq!(
            parse("2550").relative_change_from(parse("2500")),
            Some(parse("0.02"))
        );
        assert_eq!(
            parse("2450").relative_change_from(parse("2500")),
            Some(parse("-0.02"))
        );
        assert_eq!(
            parse("1385.20").relative_change_from(parse("1385.20")),
            Some(parse("0"))
        );
        assert_eq!(parse("100").relative_change_from(parse("0")), None);
        assert_eq!(parse("100").relative_change_from(parse("-50")), None);
        assert_eq!(
            Ratio::new(Decimal::MIN).relative_change_from(Ratio::new(Decimal::ONE)),
            None
        );
        assert_eq!(
            Ratio::new(Decimal::MAX).relative_change_from(Ratio::new(Decimal::new(1, 28))),
            None
        );
    }
}
