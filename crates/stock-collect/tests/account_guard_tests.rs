#[cfg(test)]
mod tests {
    use serde_json::json;
    use stock_collect::account_guard::{AccountNumbers, GuardError, Mention, Origin};

    const ACCOUNT: &str = "98765437731";
    const ORIGINS: [Origin; 2] = [Origin::Toss, Origin::Feeds];

    fn guard() -> AccountNumbers {
        AccountNumbers::from_numbers([ACCOUNT]).expect("guard")
    }

    fn found_everywhere(numbers: &AccountNumbers, spelling: &str) {
        for origin in ORIGINS {
            assert_eq!(
                numbers.mentions(spelling, origin),
                Mention::Found,
                "{spelling} {origin:?}"
            );
        }
    }

    fn clear_everywhere(numbers: &AccountNumbers, spelling: &str) {
        for origin in ORIGINS {
            assert_eq!(
                numbers.mentions(spelling, origin),
                Mention::Clear,
                "{spelling} {origin:?}"
            );
        }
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
            "4377 -31",
        ];
        for spelling in spellings {
            found_everywhere(&numbers, spelling);
        }
    }

    #[test]
    fn any_single_letter_between_digits_is_read_as_a_separator() {
        let numbers = guard();
        for separator in [
            '\u{3161}', '\u{30FC}', '\u{4E00}', '\u{318D}', '\u{FF70}', '\u{01C0}', 'x', 'a', '가',
        ] {
            let spelled = format!("98{separator}7654{separator}37{separator}731");
            found_everywhere(&numbers, &spelled);
            found_everywhere(&numbers, &format!("메모 4377{separator}31 끝"));
        }
        found_everywhere(&numbers, "4377a31");
        found_everywhere(&numbers, "98765x437731");
    }

    #[test]
    fn two_or_more_gap_letters_with_a_letter_among_them_break_the_number() {
        let numbers = guard();
        for spelling in ["4377ab31", "4377 a 31", "4377번 31", "987654는 아니고"] {
            let expected = if spelling.starts_with("987654") {
                Mention::Found
            } else {
                Mention::Clear
            };
            for origin in ORIGINS {
                assert_eq!(numbers.mentions(spelling, origin), expected, "{spelling}");
            }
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
            found_everywhere(&numbers, spelling);
        }
    }

    #[test]
    fn masks_that_still_show_the_first_six_digits_are_found() {
        let numbers = guard();
        for spelling in ["987654*****", "987-65-4****", "９８７６５４＊＊＊＊＊"] {
            found_everywhere(&numbers, spelling);
        }
    }

    #[test]
    fn five_tail_digits_are_found_in_every_row_and_four_only_in_toss_rows() {
        let numbers = guard();
        for spelling in ["끝 37731", "끝자리 37731", "*****37731", "계좌 0137731"] {
            found_everywhere(&numbers, spelling);
        }
        for spelling in ["끝 7731", "*******7731", "계좌 끝 7731번"] {
            assert_eq!(
                numbers.mentions(spelling, Origin::Toss),
                Mention::Found,
                "{spelling}"
            );
            assert_eq!(
                numbers.mentions(spelling, Origin::Feeds),
                Mention::Clear,
                "{spelling}"
            );
        }
    }

    #[test]
    fn short_tails_count_only_where_a_number_ends() {
        let numbers = guard();
        for spelling in [
            "377310",
            "77310원",
            "7731 2",
            "2026-12-15T09:30:00+09:00",
            "toss-0f3a9b",
        ] {
            clear_everywhere(&numbers, spelling);
        }
    }

    #[test]
    fn fewer_shown_digits_or_other_numbers_are_not_found() {
        let numbers = guard();
        for spelling in [
            "98765******",
            "***654377***",
            "계좌 1",
            "43773",
            "437732",
            "2026-12-15T09:30:00+09:00",
            "",
        ] {
            clear_everywhere(&numbers, spelling);
        }
    }

    #[test]
    fn unknown_numeric_letters_are_treated_as_possible_digits() {
        let numbers = guard();
        found_everywhere(&numbers, "43773\u{2460}");
        found_everywhere(&numbers, "4377\u{00B3}1");
    }

    #[test]
    fn json_values_are_checked_in_keys_strings_and_numbers() {
        let numbers = guard();
        for origin in ORIGINS {
            assert_eq!(
                numbers.mentions_value(&json!({"account": "계좌 1", "name": "삼성전자"}), origin),
                Mention::Clear
            );
            assert_eq!(
                numbers.mentions_value(&json!({"987-65-437731": "x"}), origin),
                Mention::Found
            );
            assert_eq!(
                numbers.mentions_value(&json!({"items": [{"memo": "메모 987 65 437731"}]}), origin),
                Mention::Found
            );
            assert_eq!(
                numbers.mentions_value(&json!({"value": 98_765_437_731_u64}), origin),
                Mention::Found
            );
            assert_eq!(
                numbers.mentions_any(["a", "b", "x-437731"], origin),
                Mention::Found
            );
            assert_eq!(numbers.mentions_any(["a", "b"], origin), Mention::Clear);
        }
    }

    #[test]
    fn the_accounts_body_supplies_every_account_number() {
        let body = json!({"result": [
            {"accountNo": ACCOUNT, "accountSeq": 413_i64, "accountType": "BROKERAGE"},
            {"accountNo": "555-01-234568", "accountSeq": 520_i64, "accountType": "PENSION_SAVINGS"}
        ]})
        .to_string();
        let numbers = AccountNumbers::from_accounts_body(body.as_bytes()).expect("guard");
        found_everywhere(&numbers, "437731");
        found_everywhere(&numbers, "01 234568");
        clear_everywhere(&numbers, "234567");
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
            AccountNumbers::from_accounts_body(br#"{"result": []}"#),
            Err(GuardError::Empty)
        );
        assert_eq!(
            AccountNumbers::from_accounts_body(br#"{"result": [{"accountNo": 98765437731}]}"#),
            Err(GuardError::Malformed)
        );
    }

    #[test]
    fn account_numbers_with_masks_letters_or_other_marks_are_refused() {
        for source in [
            "987-65-43**31",
            "987-65-XX7731",
            "987-65-43\u{25CF}\u{25CF}31",
            "acct 98765437731 ref 12",
            "9876543\u{2460}731",
            "987.65.437731",
            "987\u{2010}65\u{2010}437731",
            "\u{FF19}\u{FF18}\u{FF17}\u{FF16}\u{FF15}\u{FF14}\u{FF13}\u{FF17}\u{FF17}\u{FF13}\u{FF11}",
            "98765437731\n",
        ] {
            assert_eq!(
                AccountNumbers::from_numbers([source]),
                Err(GuardError::Malformed),
                "{source:?}"
            );
        }
        let body = json!({"result": [{"accountNo": "987-65-43**31"}]}).to_string();
        assert_eq!(
            AccountNumbers::from_accounts_body(body.as_bytes()),
            Err(GuardError::Malformed)
        );
        for source in ["98765437731", "987-65-437731", "987 65 437731"] {
            let built = AccountNumbers::from_numbers([source]).expect("guard");
            found_everywhere(&built, "437731");
            found_everywhere(&built, "987654");
        }
    }

    #[test]
    fn debug_output_hides_numbers() {
        let shown = format!("{:?}", guard());
        assert!(!shown.contains("437731"), "{shown}");
        assert!(!shown.contains('4'), "{shown}");
    }
}
