use super::{
    BriefingImportance, BriefingRate, ConfirmedCause, ExRightsNotice, ImportanceInput,
    ImportanceReason, ImportanceThresholds, ReportConflict, RiskDisclosureKind, ex_rights_notice,
    judge_importance, risk_disclosure_kind,
};
use crate::{NumericInput, Ratio, RatioQuotient, UntrustedText};
use std::cmp::Ordering;

fn ratio(raw: &str) -> Ratio {
    Ratio::parse(&NumericInput::try_new(raw).expect("입력")).expect("비율")
}

fn rate(raw: &str) -> BriefingRate {
    BriefingRate::from_ratio(ratio(raw))
}

fn title(raw: &str) -> UntrustedText {
    UntrustedText::try_new(raw).expect("제목")
}

const QUIET: ImportanceInput = ImportanceInput {
    risk_disclosure: None,
    change: None,
    contribution: None,
    weight: None,
    confirmed_cause: ConfirmedCause::Present,
    ex_rights: ExRightsNotice::Absent,
    conflict: ReportConflict::Absent,
};

struct Case {
    name: &'static str,
    input: ImportanceInput,
    importance: BriefingImportance,
    reason: ImportanceReason,
}

fn cases_1() -> Vec<Case> {
    vec![
        Case {
            name: "위험 공시는 다른 값과 상관없이 경고",
            input: ImportanceInput {
                risk_disclosure: Some(RiskDisclosureKind::RightsOffering),
                contribution: Some(rate("0.9")),
                change: Some(rate("0.2")),
                weight: Some(rate("0.5")),
                ex_rights: ExRightsNotice::Present,
                conflict: ReportConflict::Present,
                confirmed_cause: ConfirmedCause::Absent,
            },
            importance: BriefingImportance::Warning,
            reason: ImportanceReason::RiskDisclosure(RiskDisclosureKind::RightsOffering),
        },
        Case {
            name: "손익 기여 0.5% 경계는 경고",
            input: ImportanceInput {
                contribution: Some(rate("0.005")),
                ..QUIET
            },
            importance: BriefingImportance::Warning,
            reason: ImportanceReason::LargeContribution,
        },
        Case {
            name: "손익 기여 -0.6%도 크기로 경고",
            input: ImportanceInput {
                contribution: Some(rate("-0.006")),
                ..QUIET
            },
            importance: BriefingImportance::Warning,
            reason: ImportanceReason::LargeContribution,
        },
        Case {
            name: "손익 기여 0.4999%는 경고가 아니고 주의",
            input: ImportanceInput {
                contribution: Some(rate("0.004999")),
                ..QUIET
            },
            importance: BriefingImportance::Caution,
            reason: ImportanceReason::NotableContribution,
        },
    ]
}

fn cases_2() -> Vec<Case> {
    vec![
        Case {
            name: "손익 기여 경고가 등락·비중 경고보다 먼저",
            input: ImportanceInput {
                contribution: Some(rate("0.005")),
                change: Some(rate("0.07")),
                weight: Some(rate("0.05")),
                ..QUIET
            },
            importance: BriefingImportance::Warning,
            reason: ImportanceReason::LargeContribution,
        },
        Case {
            name: "등락 7%와 비중 5% 경계는 경고",
            input: ImportanceInput {
                change: Some(rate("0.07")),
                weight: Some(rate("0.05")),
                ..QUIET
            },
            importance: BriefingImportance::Warning,
            reason: ImportanceReason::LargeMoveAndWeight,
        },
        Case {
            name: "하락 -7%도 비중 5%면 경고",
            input: ImportanceInput {
                change: Some(rate("-0.07")),
                weight: Some(rate("0.05")),
                ..QUIET
            },
            importance: BriefingImportance::Warning,
            reason: ImportanceReason::LargeMoveAndWeight,
        },
        Case {
            name: "등락 7%여도 비중 4.99%면 경고 아님",
            input: ImportanceInput {
                change: Some(rate("0.07")),
                weight: Some(rate("0.0499")),
                ..QUIET
            },
            importance: BriefingImportance::Reference,
            reason: ImportanceReason::Routine,
        },
    ]
}

fn cases_3() -> Vec<Case> {
    vec![
        Case {
            name: "비중 5%여도 등락 6.99%면 경고 아님",
            input: ImportanceInput {
                change: Some(rate("0.0699")),
                weight: Some(rate("0.05")),
                ..QUIET
            },
            importance: BriefingImportance::Reference,
            reason: ImportanceReason::Routine,
        },
        Case {
            name: "등락 7%인데 비중을 모르면 경고 아님",
            input: ImportanceInput {
                change: Some(rate("0.07")),
                ..QUIET
            },
            importance: BriefingImportance::Reference,
            reason: ImportanceReason::Routine,
        },
        Case {
            name: "등락 3%인데 확인된 원인이 없으면 주의",
            input: ImportanceInput {
                change: Some(rate("0.03")),
                confirmed_cause: ConfirmedCause::Absent,
                ..QUIET
            },
            importance: BriefingImportance::Caution,
            reason: ImportanceReason::UnconfirmedMove,
        },
        Case {
            name: "하락 -3%인데 확인된 원인이 없으면 주의",
            input: ImportanceInput {
                change: Some(rate("-0.03")),
                confirmed_cause: ConfirmedCause::Absent,
                ..QUIET
            },
            importance: BriefingImportance::Caution,
            reason: ImportanceReason::UnconfirmedMove,
        },
    ]
}

fn cases_4() -> Vec<Case> {
    vec![
        Case {
            name: "등락 2.99%면 확인된 원인이 없어도 참고",
            input: ImportanceInput {
                change: Some(rate("0.0299")),
                confirmed_cause: ConfirmedCause::Absent,
                ..QUIET
            },
            importance: BriefingImportance::Reference,
            reason: ImportanceReason::Routine,
        },
        Case {
            name: "등락 3%여도 확인된 원인이 있으면 참고",
            input: ImportanceInput {
                change: Some(rate("0.03")),
                ..QUIET
            },
            importance: BriefingImportance::Reference,
            reason: ImportanceReason::Routine,
        },
        Case {
            name: "등락을 모르면 확인된 원인이 없어도 참고",
            input: ImportanceInput {
                confirmed_cause: ConfirmedCause::Absent,
                ..QUIET
            },
            importance: BriefingImportance::Reference,
            reason: ImportanceReason::Routine,
        },
        Case {
            name: "원인 없는 움직임이 배당락보다 먼저",
            input: ImportanceInput {
                change: Some(rate("0.03")),
                confirmed_cause: ConfirmedCause::Absent,
                ex_rights: ExRightsNotice::Present,
                conflict: ReportConflict::Present,
                contribution: Some(rate("0.002")),
                ..QUIET
            },
            importance: BriefingImportance::Caution,
            reason: ImportanceReason::UnconfirmedMove,
        },
    ]
}

fn cases_5() -> Vec<Case> {
    vec![
        Case {
            name: "배당락·권리락은 주의",
            input: ImportanceInput {
                ex_rights: ExRightsNotice::Present,
                conflict: ReportConflict::Present,
                contribution: Some(rate("0.002")),
                ..QUIET
            },
            importance: BriefingImportance::Caution,
            reason: ImportanceReason::ExRights,
        },
        Case {
            name: "보도 수치 충돌은 주의",
            input: ImportanceInput {
                conflict: ReportConflict::Present,
                contribution: Some(rate("0.002")),
                ..QUIET
            },
            importance: BriefingImportance::Caution,
            reason: ImportanceReason::ConflictingReports,
        },
        Case {
            name: "손익 기여 0.2% 경계는 주의",
            input: ImportanceInput {
                contribution: Some(rate("0.002")),
                ..QUIET
            },
            importance: BriefingImportance::Caution,
            reason: ImportanceReason::NotableContribution,
        },
        Case {
            name: "손익 기여 -0.2%도 주의",
            input: ImportanceInput {
                contribution: Some(rate("-0.002")),
                ..QUIET
            },
            importance: BriefingImportance::Caution,
            reason: ImportanceReason::NotableContribution,
        },
    ]
}

fn cases_6() -> Vec<Case> {
    vec![
        Case {
            name: "손익 기여 0.1999%는 참고",
            input: ImportanceInput {
                contribution: Some(rate("0.001999")),
                ..QUIET
            },
            importance: BriefingImportance::Reference,
            reason: ImportanceReason::Routine,
        },
        Case {
            name: "아무 조건도 없으면 참고",
            input: QUIET,
            importance: BriefingImportance::Reference,
            reason: ImportanceReason::Routine,
        },
    ]
}

fn cases() -> Vec<Case> {
    [
        cases_1(),
        cases_2(),
        cases_3(),
        cases_4(),
        cases_5(),
        cases_6(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[test]
fn importance_follows_the_first_matching_rule_in_the_table() {
    let thresholds = ImportanceThresholds::standard();
    for case in cases() {
        let verdict = judge_importance(&case.input, &thresholds);
        assert_eq!(verdict.importance(), case.importance, "{}", case.name);
        assert_eq!(verdict.reason(), case.reason, "{}", case.name);
    }
}

#[test]
fn every_risk_disclosure_kind_is_a_warning_with_its_own_reason() {
    let thresholds = ImportanceThresholds::standard();
    for kind in [
        RiskDisclosureKind::RightsOffering,
        RiskDisclosureKind::CapitalReduction,
        RiskDisclosureKind::Inquiry,
        RiskDisclosureKind::TradingHalt,
        RiskDisclosureKind::Administrative,
        RiskDisclosureKind::MaterialCorrection,
    ] {
        let verdict = judge_importance(
            &ImportanceInput {
                risk_disclosure: Some(kind),
                ..QUIET
            },
            &thresholds,
        );
        assert_eq!(verdict.importance(), BriefingImportance::Warning);
        assert_eq!(verdict.reason(), ImportanceReason::RiskDisclosure(kind));
    }
}

#[test]
fn standard_thresholds_are_the_approved_values() {
    let thresholds = ImportanceThresholds::standard();
    assert_eq!(thresholds.warning_contribution, ratio("0.005"));
    assert_eq!(thresholds.warning_move, ratio("0.07"));
    assert_eq!(thresholds.warning_weight, ratio("0.05"));
    assert_eq!(thresholds.caution_move, ratio("0.03"));
    assert_eq!(thresholds.caution_contribution, ratio("0.002"));
}

#[test]
fn thresholds_passed_in_decide_the_grade() {
    let loose = ImportanceThresholds {
        warning_contribution: ratio("0.5"),
        warning_move: ratio("0.5"),
        warning_weight: ratio("0.5"),
        caution_move: ratio("0.5"),
        caution_contribution: ratio("0.5"),
    };
    let input = ImportanceInput {
        contribution: Some(rate("0.4")),
        change: Some(rate("0.4")),
        weight: Some(rate("0.4")),
        confirmed_cause: ConfirmedCause::Absent,
        ..QUIET
    };
    assert_eq!(
        judge_importance(&input, &loose).importance(),
        BriefingImportance::Reference
    );
    assert_eq!(
        judge_importance(&input, &ImportanceThresholds::standard()).importance(),
        BriefingImportance::Warning
    );
}

#[test]
fn importance_orders_warning_before_caution_before_reference() {
    assert!(BriefingImportance::Warning < BriefingImportance::Caution);
    assert!(BriefingImportance::Caution < BriefingImportance::Reference);
}

#[test]
fn risk_disclosure_titles_are_classified_by_the_keyword_table() {
    let table = [
        (
            "주요사항보고서(유상증자결정)",
            Some(RiskDisclosureKind::RightsOffering),
        ),
        (
            "주요사항보고서(감자결정)",
            Some(RiskDisclosureKind::CapitalReduction),
        ),
        (
            "조회공시요구(현저한시황변동)",
            Some(RiskDisclosureKind::Inquiry),
        ),
        (
            "주권매매거래정지기간변경",
            Some(RiskDisclosureKind::TradingHalt),
        ),
        ("관리종목지정", Some(RiskDisclosureKind::Administrative)),
        (
            "[기재정정]투자판단관련주요경영사항",
            Some(RiskDisclosureKind::MaterialCorrection),
        ),
        (
            "유상증자 또는 감자 결정",
            Some(RiskDisclosureKind::RightsOffering),
        ),
        (
            "감자 관련 조회공시 답변",
            Some(RiskDisclosureKind::CapitalReduction),
        ),
        (
            "조회공시 답변(거래정지 관련)",
            Some(RiskDisclosureKind::Inquiry),
        ),
        (
            "거래정지 및 관리종목 지정",
            Some(RiskDisclosureKind::TradingHalt),
        ),
        (
            "[정정]관리종목 지정 투자판단 안내",
            Some(RiskDisclosureKind::Administrative),
        ),
        ("[기재정정]사업보고서", None),
        ("투자판단관련주요경영사항", None),
        ("분기보고서 (2026.09)", None),
        ("현금ㆍ현물배당결정", None),
    ];
    for (raw, expected) in table {
        assert_eq!(risk_disclosure_kind(&title(raw)), expected, "{raw}");
    }
}

#[test]
fn corrections_denials_and_lifted_measures_follow_the_keyword_table() {
    let correction = Some(RiskDisclosureKind::MaterialCorrection);
    let inquiry = Some(RiskDisclosureKind::Inquiry);
    let table = [
        ("[기재정정]주요사항보고서(전환사채권발행결정)", correction),
        ("[첨부정정]주요사항보고서(회사합병결정)", correction),
        ("주요사항보고서(전환사채권발행결정)", None),
        ("풍문또는보도에대한해명(미확정)", inquiry),
        ("풍문 또는 보도에 대한 해명", inquiry),
        ("조회공시요구(풍문또는보도)에대한답변(부인)", inquiry),
        ("주권매매거래정지", Some(RiskDisclosureKind::TradingHalt)),
        ("매매정지 안내", Some(RiskDisclosureKind::TradingHalt)),
        ("주권 매매거래 정지", Some(RiskDisclosureKind::TradingHalt)),
        ("주권매매거래정지해제", None),
        ("매매정지 해제", None),
        ("관리종목지정해제", None),
        ("관리종목 지정 해제", None),
        ("Form 8-K Unregistered Sales of Equity Securities", None),
    ];
    for (raw, expected) in table {
        assert_eq!(risk_disclosure_kind(&title(raw)), expected, "{raw}");
    }
}

#[test]
fn rights_offering_titles_as_dart_writes_them_are_all_caught() {
    let offering = Some(RiskDisclosureKind::RightsOffering);
    let table = [
        ("주요사항보고서(유상증자결정)", offering),
        ("주요사항보고서(유무상증자결정)", offering),
        ("[기재정정]주요사항보고서(유상증자결정)", offering),
        ("[기재정정]주요사항보고서(유무상증자결정)", offering),
        ("[첨부정정]주요사항보고서(유무상증자결정)", offering),
        ("[첨부추가]주요사항보고서(유상증자결정)", offering),
        ("유상증자결정", offering),
        ("유무상증자결정", offering),
        ("[정정]유상증자결정", offering),
        ("유상증자결정(자회사의 주요경영사항)", offering),
        ("유상증자1차발행가액결정", offering),
        ("유상증자최종발행가액확정", offering),
        ("유상증자또는주식관련사채등의발행결과(자율공시)", offering),
        ("유상증자결정 철회", offering),
        ("주요사항보고서(무상증자결정)", None),
        (
            "[기재정정]주요사항보고서(무상증자결정)",
            Some(RiskDisclosureKind::MaterialCorrection),
        ),
        ("무상증자결정", None),
        ("주요사항보고서(전환사채권발행결정)", None),
    ];
    for (raw, expected) in table {
        assert_eq!(risk_disclosure_kind(&title(raw)), expected, "{raw}");
    }
}

#[test]
fn ex_rights_notice_is_found_in_titles() {
    let table = [
        ("삼성전자 오늘 배당락", ExRightsNotice::Present),
        ("권리락(유상증자) 안내", ExRightsNotice::Present),
        ("현금ㆍ현물배당결정", ExRightsNotice::Absent),
        ("권리 행사 안내", ExRightsNotice::Absent),
    ];
    for (raw, expected) in table {
        assert_eq!(ex_rights_notice(&title(raw)), expected, "{raw}");
    }
}

#[test]
fn rate_keeps_the_value_of_exact_and_approximate_quotients() {
    let exact = crate::exact_arithmetic::divide(
        crate::Amount::new(rust_decimal::Decimal::new(1, 0)),
        crate::Amount::new(rust_decimal::Decimal::new(4, 0)),
    )
    .expect("나눗셈");
    assert_eq!(exact, RatioQuotient::Exact(ratio("0.25")));
    assert_eq!(BriefingRate::from_quotient(exact).as_ratio(), ratio("0.25"));
    let approximate = crate::exact_arithmetic::divide(
        crate::Amount::new(rust_decimal::Decimal::new(1, 0)),
        crate::Amount::new(rust_decimal::Decimal::new(3, 0)),
    )
    .expect("나눗셈");
    let RatioQuotient::Approximate(value) = approximate else {
        panic!("근사값이어야 한다");
    };
    assert_eq!(
        BriefingRate::from_quotient(approximate)
            .as_ratio()
            .as_decimal(),
        value.as_decimal()
    );
}

#[test]
fn rates_compare_by_magnitude() {
    let small = BriefingRate::from_ratio(ratio("0.01"));
    let large = BriefingRate::from_ratio(ratio("-0.02"));
    assert_eq!(small.cmp_magnitude(&large), Ordering::Less);
    assert_eq!(large.cmp_magnitude(&small), Ordering::Greater);
    assert_eq!(
        large.cmp_magnitude(&BriefingRate::from_ratio(ratio("0.02"))),
        Ordering::Equal
    );
}
