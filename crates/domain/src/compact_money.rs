use crate::{Currency, DisplayDigits, Money};
use rust_decimal::Decimal;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AmountScale {
    One,
    TenThousand,
    HundredMillion,
    Trillion,
}

impl AmountScale {
    const fn places(self) -> u32 {
        match self {
            Self::One => 0,
            Self::TenThousand => 4,
            Self::HundredMillion => 8,
            Self::Trillion => 12,
        }
    }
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
    let value = money.amount().as_decimal();
    let mut digits = value;
    let mut scale = AmountScale::One;
    for larger in [
        AmountScale::TenThousand,
        AmountScale::HundredMillion,
        AmountScale::Trillion,
    ] {
        if digits.abs() < Decimal::from(10_000_i64) {
            break;
        }
        let Some(shifted) = crate::money_display::shifted_to_one_decimal(value, larger.places())
        else {
            break;
        };
        digits = shifted;
        scale = larger;
    }
    CompactMoney {
        digits: DisplayDigits::from_decimal(digits),
        scale,
        currency: money.currency(),
    }
}

#[cfg(test)]
mod tests {
    use super::{AmountScale, display_compact_money};
    use crate::{Currency, Money, NumericInput};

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
}
