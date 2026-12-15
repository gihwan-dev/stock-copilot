#[cfg(test)]
mod tests {
    use serde_json::json;
    use stock_collect::account_guard::{AccountNumbers, GuardError, Mention};

    const ACCOUNT: &str = "98765437731";

    fn guard() -> AccountNumbers {
        AccountNumbers::from_numbers([ACCOUNT]).expect("guard")
    }

    #[test]
    fn every_separator_spelling_of_the_number_is_found() {
        let numbers = guard();
        let spellings = [
            "98765437731",
            "987-65-437731",
            "987 65 437731",
            "987.65.437731",
            "987_65_437731",
            "987/65/437731",
            "987\u{2010}65\u{2011}437731",
            "987\u{2012}65\u{2013}437731",
            "987\u{2014}65\u{2015}437731",
            "987\u{2212}65\u{FE63}437731",
            "987\u{FF0D}65\u{FF0D}437731",
            "987\u{00A0}65\u{3000}437731",
            "987\u{200B}65\u{2060}437731",
            "\u{FF19}\u{FF18}\u{FF17}\u{FF16}\u{FF15}\u{FF14}\u{FF13}\u{FF17}\u{FF17}\u{FF13}\u{FF11}",
            "\u{0669}\u{0668}\u{0667}-\u{0666}\u{0665}-\u{0664}\u{0663}\u{0667}\u{0667}\u{0663}\u{0661}",
            "계좌98765437731번",
            "acct-987-65-437731-x",
            "메모 (987) 65·437731",
        ];
        for spelling in spellings {
            assert_eq!(numbers.mentions(spelling), Mention::Found, "{spelling}");
        }
    }

    #[test]
    fn masked_spellings_that_still_show_six_tail_digits_are_found() {
        let numbers = guard();
        for spelling in [
            "*****437731",
            "987-**-437731",
            "●●●●●437731",
            "＊＊＊＊＊４３７７３１",
            "끝자리 437731",
            "437731",
            "xx437731yy",
        ] {
            assert_eq!(numbers.mentions(spelling), Mention::Found, "{spelling}");
        }
    }

    #[test]
    fn masks_that_still_show_the_first_six_digits_are_found() {
        let numbers = guard();
        for spelling in ["987654*****", "987-65-4****", "９８７６５４＊＊＊＊＊"] {
            assert_eq!(numbers.mentions(spelling), Mention::Found, "{spelling}");
        }
    }

    #[test]
    fn fewer_than_six_shown_digits_or_other_numbers_are_not_found() {
        let numbers = guard();
        for spelling in [
            "*******7731",
            "끝자리 37731",
            "98765******",
            "***654377***",
            "계좌 1",
            "43773",
            "437732",
            "2026-12-15T09:30:00+09:00",
            "4377a31",
            "",
        ] {
            assert_eq!(numbers.mentions(spelling), Mention::Clear, "{spelling}");
        }
    }

    #[test]
    fn unknown_numeric_letters_are_treated_as_possible_digits() {
        let numbers = guard();
        assert_eq!(numbers.mentions("43773\u{2460}"), Mention::Found);
        assert_eq!(numbers.mentions("4377\u{00B3}1"), Mention::Found);
    }

    #[test]
    fn json_values_are_checked_in_keys_strings_and_numbers() {
        let numbers = guard();
        assert_eq!(
            numbers.mentions_value(&json!({"account": "계좌 1", "name": "삼성전자"})),
            Mention::Clear
        );
        assert_eq!(
            numbers.mentions_value(&json!({"987-65-437731": "x"})),
            Mention::Found
        );
        assert_eq!(
            numbers.mentions_value(&json!({"items": [{"memo": "메모 987 65 437731"}]})),
            Mention::Found
        );
        assert_eq!(
            numbers.mentions_value(&json!({"value": 98_765_437_731_u64})),
            Mention::Found
        );
        assert_eq!(numbers.mentions_any(["a", "b", "x-437731"]), Mention::Found);
        assert_eq!(numbers.mentions_any(["a", "b"]), Mention::Clear);
    }

    #[test]
    fn the_accounts_body_supplies_every_account_number() {
        let body = json!({"result": [
            {"accountNo": ACCOUNT, "accountSeq": 413_i64, "accountType": "BROKERAGE"},
            {"accountNo": "555-01-234568", "accountSeq": 520_i64, "accountType": "PENSION_SAVINGS"}
        ]})
        .to_string();
        let numbers = AccountNumbers::from_accounts_body(body.as_bytes()).expect("guard");
        assert_eq!(numbers.mentions("437731"), Mention::Found);
        assert_eq!(numbers.mentions("01 234568"), Mention::Found);
        assert_eq!(numbers.mentions("234567"), Mention::Clear);
    }

    #[test]
    fn unusable_account_sources_are_refused_instead_of_guarding_nothing() {
        assert_eq!(
            AccountNumbers::from_accounts_body(b"not json"),
            Err(GuardError::Malformed)
        );
        assert_eq!(
            AccountNumbers::from_accounts_body(br#"{"result": [{"accountSeq": 1}]}"#),
            Err(GuardError::Malformed)
        );
        assert_eq!(
            AccountNumbers::from_accounts_body(br#"{"result": {"accountNo": "98765437731"}}"#),
            Err(GuardError::Malformed)
        );
        assert_eq!(
            AccountNumbers::from_numbers(["1234567"]),
            Err(GuardError::TooShort)
        );
        assert_eq!(
            AccountNumbers::from_numbers(["9876543\u{2460}731"]),
            Err(GuardError::Malformed)
        );
        assert_eq!(
            AccountNumbers::from_accounts_body(br#"{"result": []}"#),
            Err(GuardError::Empty)
        );
        assert_eq!(
            AccountNumbers::from_accounts_body(br#"{"result": [{"accountNo": 98765437731}]}"#),
            Err(GuardError::Malformed)
        );
    }

    #[test]
    fn no_known_numbers_find_nothing_and_debug_output_hides_numbers() {
        assert_eq!(AccountNumbers::none().mentions(ACCOUNT), Mention::Clear);
        let shown = format!("{:?}", guard());
        assert!(!shown.contains("437731"), "{shown}");
        assert!(!shown.contains('4'), "{shown}");
    }
}
