use crate::{Amount, Currency, DisplayDigits, Money};
use rust_decimal::Decimal;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AmountScale {
    One,
    TenThousand,
    HundredMillion,
    Trillion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactMoney {
    digits: DisplayDigits,
    scale: AmountScale,
    currency: Currency,
}

impl CompactMoney {
    #[must_use]
    pub const fn digits(&self) -> &DisplayDigits {
        &self.digits
    }

    #[must_use]
    pub const fn scale(&self) -> AmountScale {
        self.scale
    }

    #[must_use]
    pub const fn currency(&self) -> Currency {
        self.currency
    }
}

#[must_use]
pub fn display_compact_money(money: &Money) -> CompactMoney {
    let value = money.amount();
    let mut digits = value;
    let mut scale = AmountScale::One;
    for larger in [
        AmountScale::TenThousand,
        AmountScale::HundredMillion,
        AmountScale::Trillion,
    ] {
        let Some(shifted) = in_larger_unit(digits, value, larger) else {
            break;
        };
        digits = shifted;
        scale = larger;
    }
    CompactMoney {
        digits: DisplayDigits::from_amount(digits),
        scale,
        currency: money.currency(),
    }
}

fn in_larger_unit(digits: Amount, value: Amount, larger: AmountScale) -> Option<Amount> {
    if digits.as_decimal().abs() < Decimal::from(10_000_i64) {
        return None;
    }
    crate::money_display::shifted_to_one_decimal(value, larger)
}

#[cfg(test)]
mod tests {
    use super::{AmountScale, display_compact_money};
    use crate::money_display::shifted_to_one_decimal;
    use crate::{Amount, Currency, Money, NumericInput};
    use rust_decimal::Decimal;

    fn shown(raw: &str, currency: Currency) -> (String, AmountScale) {
        let money =
            Money::parse(&NumericInput::try_new(raw).expect("입력"), currency).expect("금액");
        let compact = display_compact_money(&money);
        assert_eq!(compact.currency(), currency);
        (compact.digits().as_str().to_owned(), compact.scale())
    }

    #[test]
    fn large_amounts_are_shortened_to_one_decimal_of_the_largest_fitting_unit() {
        for (raw, digits, scale) in [
            ("3208273246000", "3.2", AmountScale::Trillion),
            ("1000000000000", "1", AmountScale::Trillion),
            ("999940000000", "9999.4", AmountScale::HundredMillion),
            ("999996000000", "1", AmountScale::Trillion),
            ("123456789", "1.2", AmountScale::HundredMillion),
            ("55000", "5.5", AmountScale::TenThousand),
            ("10000", "1", AmountScale::TenThousand),
            ("-3208273246000", "-3.2", AmountScale::Trillion),
            ("-45100000000", "-451", AmountScale::HundredMillion),
        ] {
            assert_eq!(shown(raw, Currency::Krw), (digits.to_owned(), scale));
        }
    }

    #[test]
    fn amounts_below_ten_thousand_keep_every_digit() {
        for raw in ["9999", "125", "0", "-9999", "112.35"] {
            assert_eq!(
                shown(raw, Currency::Usd),
                (raw.to_owned(), AmountScale::One)
            );
        }
        assert_eq!(
            shown("9999.96", Currency::Usd),
            ("9999.96".to_owned(), AmountScale::One)
        );
    }

    #[test]
    fn shifting_keeps_the_unit_for_one_and_refuses_more_decimals_than_fit() {
        assert_eq!(
            shifted_to_one_decimal(Amount::new(Decimal::new(1234, 2)), AmountScale::One),
            Some(Amount::new(Decimal::new(123, 1)))
        );
        assert_eq!(
            shifted_to_one_decimal(Amount::new(Decimal::new(1, 28)), AmountScale::TenThousand),
            None
        );
    }
}
