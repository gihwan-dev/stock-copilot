use rust_decimal::Decimal;

use super::{StatementLayout, statement_layout};
use crate::{Amount, UntrustedText};

fn lines(rows: &[&str]) -> Vec<(UntrustedText, Amount)> {
    rows.iter()
        .map(|label| {
            (
                UntrustedText::try_new(label).expect("계정"),
                Amount::new(Decimal::from(100_u32)),
            )
        })
        .collect()
}

#[test]
fn bank_insurer_and_card_statements_read_as_the_financial_layout() {
    for rows in [
        vec![
            "BS: 자산총계",
            "BS: 예수부채",
            "IS: 순이자이익",
            "IS: 당기순이익",
        ],
        vec!["BS: 자산총계", "BS: 보험계약부채", "IS: 보험서비스결과"],
        vec!["BS: 자산총계", "BS: 고객예수금", "IS: 수입수수료"],
        vec!["BS: 자산총계", "BS: 신용카드자산", "IS: 영업수익"],
        vec!["BS: 대출채권", "IS: 순수수료이익"],
    ] {
        assert_eq!(statement_layout(&lines(&rows)), StatementLayout::Financial);
    }
}

#[test]
fn a_manufacturer_with_interest_income_and_withholdings_stays_general() {
    let rows = lines(&[
        "BS: 자산총계",
        "BS: 예수금",
        "BS: 단기금융상품",
        "IS: 매출액",
        "IS: 영업이익",
        "IS: 이자수익",
        "IS: 금융수익",
        "CF: 영업활동현금흐름",
    ]);
    assert_eq!(statement_layout(&rows), StatementLayout::General);
}

#[test]
fn a_marker_in_the_wrong_statement_does_not_count() {
    let rows = lines(&["IS: 예수부채", "CF: 대출채권", "BS: 순이자이익"]);
    assert_eq!(statement_layout(&rows), StatementLayout::General);
}
