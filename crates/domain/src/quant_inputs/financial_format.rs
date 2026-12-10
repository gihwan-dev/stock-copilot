use super::{
    AccountName, AccountPattern, AnnualFinancials, FinancialsExtraction, LossSignPolicy,
    ParsedLine, StandardAccount, StatementLayout, StatementSection, ZERO_AMT, apply_sign,
    extract_annual_financials_or_zero_cash, first_match_with_policy, income_sign_policy,
    net_income_patterns, operating_patterns, parse_lines,
};
use crate::{Amount, UntrustedText};

fn financial_income_codes() -> [StandardAccount; 6] {
    [
        "ifrs-full_InterestRevenueExpense",
        "ifrs-full_FeeAndCommissionIncomeExpense",
        "ifrs-full_FeeAndCommissionIncome",
        "ifrs-full_InsuranceServiceResult",
        "dart_InsuranceRevenueExpense",
        "ifrs-full_InsuranceRevenue",
    ]
    .map(StandardAccount::new)
}

fn financial_income_names() -> [AccountPattern; 12] {
    [
        "순이자손익",
        "순이자이익",
        "이자이익",
        "순수수료손익",
        "순수수료이익",
        "수수료수익",
        "수입수수료",
        "보험서비스결과",
        "보험손익",
        "순보험손익",
        "보험수익",
        "보험영업수익",
    ]
    .map(AccountName::new)
    .map(AccountPattern::normal)
}

fn general_signature_codes() -> [StandardAccount; 3] {
    [
        "dart_OperatingIncomeLoss",
        "ifrs-full_CostOfSales",
        "ifrs-full_GrossProfit",
    ]
    .map(StandardAccount::new)
}

fn general_signature_names() -> [AccountPattern; 8] {
    [
        "매출액",
        "수익(매출액)",
        "매출액(수익)",
        "매출",
        "매출총액",
        "상품매출및제품매출",
        "매출원가",
        "매출총이익",
    ]
    .map(AccountName::new)
    .map(AccountPattern::normal)
}

fn asset_codes() -> [StandardAccount; 1] {
    [StandardAccount::new("ifrs-full_Assets")]
}

fn asset_names() -> [AccountPattern; 4] {
    ["자산총계", "총자산", "자산합계", "TotalAssets"]
        .map(AccountName::new)
        .map(AccountPattern::normal)
}

fn equity_codes() -> [StandardAccount; 2] {
    [
        "ifrs-full_EquityAttributableToOwnersOfParent",
        "ifrs-full_Equity",
    ]
    .map(StandardAccount::new)
}

fn equity_names() -> [AccountPattern; 9] {
    [
        "지배기업의소유주에게귀속되는자본",
        "지배기업소유주지분",
        "지배기업의소유주지분",
        "지배주주지분",
        "지배기업주주지분",
        "지배기업지분",
        "자본총계",
        "총자본",
        "자본합계",
    ]
    .map(AccountName::new)
    .map(AccountPattern::normal)
}

fn net_income_codes() -> [StandardAccount; 2] {
    [
        "ifrs-full_ProfitLossAttributableToOwnersOfParent",
        "ifrs-full_ProfitLoss",
    ]
    .map(StandardAccount::new)
}

fn financial_net_income_names() -> Vec<AccountPattern> {
    let owners = [
        AccountPattern::normal(AccountName::new("지배기업주주지분순이익")),
        AccountPattern::normal(AccountName::new("지배기업주주지분당기순이익")),
        AccountPattern::normal(AccountName::new("지배기업주주지분순손익")),
        AccountPattern::loss(AccountName::new("지배기업주주지분순손실")),
        AccountPattern::normal(AccountName::new(
            "지배기업의소유주에게귀속되는연결당기순이익",
        )),
    ];
    owners.into_iter().chain(net_income_patterns()).collect()
}

fn operating_codes() -> [StandardAccount; 2] {
    [
        "ifrs-full_ProfitLossFromOperatingActivities",
        "dart_OperatingIncomeLoss",
    ]
    .map(StandardAccount::new)
}

fn pattern_named_like(line: &ParsedLine<'_>) -> AccountPattern {
    let name = AccountName::new(line.account.as_untrusted_str()).normalize();
    let pure_loss = name.as_str().contains("손실")
        && !name.as_str().contains("이익")
        && !name.as_str().contains("손익");
    if pure_loss {
        AccountPattern::loss(name)
    } else {
        AccountPattern::normal(name)
    }
}

fn coded_amount(
    line: &ParsedLine<'_>,
    section: StatementSection,
    code: &StandardAccount,
    policy: LossSignPolicy,
) -> Option<Amount> {
    (line.section == section && line.standard.as_ref() == Some(code))
        .then(|| apply_sign(line.amount, &pattern_named_like(line), policy))
}

fn first_coded_match(
    parsed: &[ParsedLine<'_>],
    section: StatementSection,
    codes: &[StandardAccount],
    policy: LossSignPolicy,
) -> Option<Amount> {
    codes.iter().find_map(|code| {
        parsed
            .iter()
            .find_map(|line| coded_amount(line, section, code, policy))
    })
}

fn coded_or_named(
    parsed: &[ParsedLine<'_>],
    section: StatementSection,
    codes: &[StandardAccount],
    names: &[AccountPattern],
    policy: LossSignPolicy,
) -> Option<Amount> {
    first_coded_match(parsed, section, codes, policy)
        .or_else(|| first_match_with_policy(parsed, section, names, policy))
}

fn credit_loss_signals() -> [[AccountPattern; 2]; 2] {
    [
        ["신용손실충당금전입액", "신용이익(손실)충당금전입액"],
        [
            "금융자산신용손실충당금전입액",
            "금융자산신용이익(손실)충당금전입액",
        ],
    ]
    .map(|names| names.map(AccountName::new).map(AccountPattern::normal))
}

fn named_signals() -> Vec<Vec<AccountPattern>> {
    financial_income_names()
        .into_iter()
        .map(|pattern| vec![pattern])
        .chain(credit_loss_signals().into_iter().map(Vec::from))
        .collect()
}

fn coded_layout(parsed: &[ParsedLine<'_>]) -> StatementLayout {
    let income = StatementSection::Income;
    let policy = LossSignPolicy::KeepSigned;
    let financial_item = coded_or_named(
        parsed,
        income,
        &financial_income_codes(),
        &financial_income_names(),
        policy,
    );
    let general_signature = coded_or_named(
        parsed,
        income,
        &general_signature_codes(),
        &general_signature_names(),
        policy,
    );
    match (financial_item, general_signature) {
        (Some(_), None) => StatementLayout::Financial,
        (Some(_) | None, Some(_)) | (None, None) => StatementLayout::General,
    }
}

fn named_layout(parsed: &[ParsedLine<'_>]) -> StatementLayout {
    let income = StatementSection::Income;
    let policy = LossSignPolicy::KeepSigned;
    let general_signature =
        first_match_with_policy(parsed, income, &general_signature_names(), policy);
    let evidence = named_signals()
        .iter()
        .filter(|signal| first_match_with_policy(parsed, income, signal, policy).is_some())
        .count();
    match (general_signature, evidence) {
        (None, 2..) => StatementLayout::Financial,
        (None, 0 | 1) | (Some(_), _) => StatementLayout::General,
    }
}

#[must_use]
pub fn scoring_statement_layout(lines: &[(UntrustedText, Amount)]) -> StatementLayout {
    let parsed = parse_lines(lines);
    if parsed.iter().any(|line| line.standard.is_some()) {
        coded_layout(&parsed)
    } else {
        named_layout(&parsed)
    }
}

#[must_use]
pub fn extract_financial_sector_annuals(lines: &[(UntrustedText, Amount)]) -> FinancialsExtraction {
    let parsed = parse_lines(lines);
    let balance = StatementSection::BalanceSheet;
    let income = StatementSection::Income;
    let balance_policy = LossSignPolicy::NegatePositive;
    let income_policy = income_sign_policy(&parsed);
    let found = (
        coded_or_named(
            &parsed,
            balance,
            &asset_codes(),
            &asset_names(),
            balance_policy,
        ),
        coded_or_named(
            &parsed,
            balance,
            &equity_codes(),
            &equity_names(),
            balance_policy,
        ),
        coded_or_named(
            &parsed,
            income,
            &net_income_codes(),
            &financial_net_income_names(),
            income_policy,
        ),
        coded_or_named(
            &parsed,
            income,
            &operating_codes(),
            &operating_patterns(),
            income_policy,
        ),
    );
    let (Some(total_assets), Some(equity), Some(net_income), Some(operating_income)) = found else {
        return FinancialsExtraction::MissingCoreAccount;
    };
    FinancialsExtraction::Complete(AnnualFinancials {
        revenue: ZERO_AMT,
        operating_income,
        net_income,
        total_assets,
        equity,
        cash_and_short_inv: ZERO_AMT,
        total_debt: ZERO_AMT,
        operating_cash_flow: ZERO_AMT,
        capital_expenditure: ZERO_AMT,
    })
}

#[must_use]
pub fn extract_annual_financials_for_layout(
    lines: &[(UntrustedText, Amount)],
    layout: StatementLayout,
) -> FinancialsExtraction {
    match layout {
        StatementLayout::General => extract_annual_financials_or_zero_cash(lines),
        StatementLayout::Financial => extract_financial_sector_annuals(lines),
    }
}
