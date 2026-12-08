#[cfg(test)]
mod tests {
    use domain::{Amount, AmountInput, MacroSeriesShape, monthly_macro_factor_z_score};

    fn amt(raw: &str) -> Amount {
        Amount::parse(&AmountInput::new(raw)).expect("amount")
    }

    #[test]
    fn monthly_macro_factor_z_score_requires_two_years_and_detects_yoy_shifts() {
        let too_short = vec![amt("100"); 23];
        assert_eq!(
            monthly_macro_factor_z_score(&too_short, MacroSeriesShape::PositivePrice),
            None
        );

        let flat = vec![amt("100"); 30];
        assert_eq!(
            monthly_macro_factor_z_score(&flat, MacroSeriesShape::PositivePrice),
            Some(amt("0"))
        );

        let mut rising: Vec<Amount> = ["100", "101", "100", "102"]
            .into_iter()
            .cycle()
            .take(35)
            .map(amt)
            .collect();
        rising.push(amt("145"));
        let positive = monthly_macro_factor_z_score(&rising, MacroSeriesShape::PositivePrice)
            .expect("positive z");
        assert!(positive.as_decimal().is_sign_positive());

        let mut falling: Vec<Amount> = ["100", "101", "100", "102"]
            .into_iter()
            .cycle()
            .take(35)
            .map(amt)
            .collect();
        falling.push(amt("70"));
        let negative = monthly_macro_factor_z_score(&falling, MacroSeriesShape::PositivePrice)
            .expect("negative z");
        assert!(negative.as_decimal().is_sign_negative());
    }
}
