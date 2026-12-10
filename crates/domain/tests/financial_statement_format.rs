#[cfg(test)]
mod tests {
    use domain::{
        Amount, AmountInput, AnnualFinancials, FinancialsExtraction, StatementLayout,
        UntrustedText, extract_annual_financials_for_layout,
        extract_annual_financials_or_zero_cash, extract_financial_sector_annuals,
        scoring_statement_layout, statement_layout,
    };

    fn lines(rows: &[(&str, i64)]) -> Vec<(UntrustedText, Amount)> {
        rows.iter()
            .map(|(label, value)| (UntrustedText::try_new(label).expect("계정"), won(*value)))
            .collect()
    }

    fn won(value: i64) -> Amount {
        Amount::parse(&AmountInput::new(&value.to_string())).expect("금액")
    }

    fn financial_year(assets: i64, equity: i64, net: i64, operating: i64) -> AnnualFinancials {
        AnnualFinancials {
            revenue: won(0),
            operating_income: won(operating),
            net_income: won(net),
            total_assets: won(assets),
            equity: won(equity),
            cash_and_short_inv: won(0),
            total_debt: won(0),
            operating_cash_flow: won(0),
            capital_expenditure: won(0),
        }
    }

    fn coded_bank() -> Vec<(UntrustedText, Amount)> {
        lines(&[
            ("BS@dart_CashAndDuefromBanks: 현금 및 예치금", 340),
            ("BS@ifrs-full_Assets: 자산총계", 7_900),
            ("BS@ifrs-full_Equity: 자본총계", 610),
            (
                "BS@ifrs-full_EquityAttributableToOwnersOfParent: 지배기업주주지분",
                590,
            ),
            ("BS@ifrs-full_BondsIssued: 사채", 800),
            ("CIS@ifrs-full_RevenueFromInterest: 이자수익", 290),
            ("CIS@ifrs-full_InterestRevenueExpense: 순이자손익", 130),
            (
                "CIS@ifrs-full_ProfitLossFromOperatingActivities: 영업이익",
                85,
            ),
            ("CIS@ifrs-full_ProfitLoss: 당기순이익", 59),
            (
                "CIS@ifrs-full_ProfitLossAttributableToOwnersOfParent: 지배기업주주지분순이익",
                58,
            ),
            (
                "CF@ifrs-full_CashFlowsFromUsedInOperatingActivities: 영업활동으로부터의 현금흐름",
                42,
            ),
        ])
    }

    #[test]
    fn a_coded_bank_reads_owner_profit_owner_equity_and_operating_profit() {
        let bank = coded_bank();
        assert_eq!(scoring_statement_layout(&bank), StatementLayout::Financial);
        assert_eq!(
            extract_financial_sector_annuals(&bank),
            FinancialsExtraction::Complete(financial_year(7_900, 590, 58, 85))
        );
        assert_eq!(
            extract_annual_financials_for_layout(&bank, StatementLayout::Financial),
            extract_financial_sector_annuals(&bank)
        );
    }

    #[test]
    fn an_uncoded_insurer_still_reads_by_account_names() {
        let insurer = lines(&[
            ("BS: 자산총계", 3_500),
            ("BS: 자본총계", 640),
            ("BS: 지배기업주주지분", 620),
            ("BS: 보험계약부채", 2_300),
            ("IS: 보험수익", 210),
            ("IS: 보험서비스결과", 31),
            ("IS: 영업이익", 26),
            ("IS: 당기순이익", 24),
            ("IS: 지배기업주주지분순이익", 23),
        ]);
        assert_eq!(
            scoring_statement_layout(&insurer),
            StatementLayout::Financial
        );
        assert_eq!(
            extract_financial_sector_annuals(&insurer),
            FinancialsExtraction::Complete(financial_year(3_500, 620, 23, 26))
        );
    }

    #[test]
    fn a_platform_with_a_bank_and_an_insurer_inside_stays_general() {
        for platform in [
            lines(&[
                ("BS@ifrs-full_Assets: 자산총계", 2_700),
                ("BS@ifrs-full_Equity: 자본총계", 1_100),
                ("BS@ifrs-full_CurrentDepositsFromCustomers: 예수부채", 300),
                ("BS: 보험계약부채", 90),
                ("CIS@ifrs-full_Revenue: 매출액", 810),
                ("CIS@ifrs-full_InsuranceRevenue: 보험수익", 40),
                ("CIS@dart_OperatingIncomeLoss: 영업이익", 73),
                ("CIS@ifrs-full_ProfitLoss: 당기순이익", 52),
                (
                    "CF@ifrs-full_CashFlowsFromUsedInOperatingActivities: 영업활동현금흐름",
                    140,
                ),
            ]),
            lines(&[
                ("BS: 자산총계", 2_700),
                ("BS: 자본총계", 1_100),
                ("BS: 예수부채", 300),
                ("BS: 보험계약부채", 90),
                ("CIS: 매출액", 810),
                ("CIS: 보험수익", 40),
                ("CIS: 영업이익", 73),
                ("CIS: 당기순이익", 52),
                ("CF: 영업활동현금흐름", 140),
            ]),
        ] {
            assert_eq!(statement_layout(&platform), StatementLayout::Financial);
            assert_eq!(
                scoring_statement_layout(&platform),
                StatementLayout::General
            );
            assert_eq!(
                extract_annual_financials_for_layout(&platform, StatementLayout::General),
                extract_annual_financials_or_zero_cash(&platform)
            );
        }
    }

    #[test]
    fn a_coded_operating_line_outranks_the_name_rule_of_a_general_company() {
        let maker = lines(&[
            ("BS@ifrs-full_Assets: 자산총계", 3_600),
            ("BS@ifrs-full_Equity: 자본총계", 1_150),
            ("CIS@dart_OperatingIncomeLoss: 영업이익", 114),
            ("CIS@ifrs-full_FeeAndCommissionIncome: 금융수수료수익", 9),
            ("CIS@ifrs-full_ProfitLoss: 당기순이익", 103),
        ]);
        assert_eq!(scoring_statement_layout(&maker), StatementLayout::General);
    }

    #[test]
    fn financial_income_outside_the_income_statement_does_not_count() {
        let statements = lines(&[
            ("BS@ifrs-full_Assets: 자산총계", 3_600),
            ("BS@ifrs-full_Equity: 자본총계", 1_150),
            ("CF@ifrs-full_InsuranceServiceResult: 보험계약관련손익", 50),
            ("BS: 순이자이익", 12),
            ("CIS@ifrs-full_ProfitLoss: 당기순이익", 103),
        ]);
        assert_eq!(
            scoring_statement_layout(&statements),
            StatementLayout::General
        );
    }

    #[test]
    fn a_bank_without_operating_profit_is_missing_a_core_account() {
        let bank = lines(&[
            ("BS@ifrs-full_Assets: 자산총계", 7_000),
            ("BS@ifrs-full_Equity: 자본총계", 500),
            ("IS@ifrs-full_InterestRevenueExpense: 순이자이익", 120),
            ("IS@ifrs-full_ProfitLoss: 당기순이익", 40),
        ]);
        assert_eq!(scoring_statement_layout(&bank), StatementLayout::Financial);
        assert_eq!(
            extract_financial_sector_annuals(&bank),
            FinancialsExtraction::MissingCoreAccount
        );
    }

    #[test]
    fn a_coded_loss_keeps_its_sign_as_a_negative_profit() {
        let losing = lines(&[
            ("BS@ifrs-full_Assets: 자산총계", 900),
            ("BS@ifrs-full_Equity: 자본총계", 80),
            (
                "IS@ifrs-full_FeeAndCommissionIncomeExpense: 순수수료손익",
                12,
            ),
            (
                "IS@ifrs-full_ProfitLossFromOperatingActivities: 영업손익",
                -15,
            ),
            ("IS@ifrs-full_ProfitLoss: 당기순손익", -11),
        ]);
        assert_eq!(
            extract_financial_sector_annuals(&losing),
            FinancialsExtraction::Complete(financial_year(900, 80, -11, -15))
        );
    }

    #[test]
    fn a_coded_loss_name_with_an_unsigned_amount_reads_as_a_negative_profit() {
        let losing = lines(&[
            ("BS@ifrs-full_Assets: 자산총계", 900),
            ("BS@ifrs-full_Equity: 자본총계", 80),
            (
                "IS@ifrs-full_FeeAndCommissionIncomeExpense: 순수수료손익",
                12,
            ),
            (
                "IS@ifrs-full_ProfitLossFromOperatingActivities: 영업손실",
                15,
            ),
            ("IS@ifrs-full_ProfitLoss: 당기순손실", 11),
        ]);
        assert_eq!(
            extract_financial_sector_annuals(&losing),
            FinancialsExtraction::Complete(financial_year(900, 80, -11, -15))
        );
    }

    #[test]
    fn an_uncoded_payment_company_with_one_fee_line_stays_general() {
        let payments = lines(&[
            ("BS: 자산총계", 5_339),
            ("BS: 자본총계", 1_900),
            ("BS: 예수부채", 1_690),
            ("BS: 보험계약부채", 16),
            ("CIS: 영업수익", 958),
            ("CIS: 수수료수익", 610),
            ("CIS: 이자수익", 70),
            ("CIS: 영업이익(손실)", 50),
            ("CIS: 당기순손익", 55),
        ]);
        assert_eq!(statement_layout(&payments), StatementLayout::Financial);
        assert_eq!(
            scoring_statement_layout(&payments),
            StatementLayout::General
        );
    }

    #[test]
    fn uncoded_names_need_two_financial_income_signals() {
        let securities = lines(&[
            ("BS: 자산총계", 1_500),
            ("BS: 지배주주지분", 133),
            ("BS: 예수부채", 179),
            ("CIS: 영업수익", 300),
            ("CIS: 수수료수익", 25),
            ("CIS: 신용손실충당금전입액", -2),
            ("CIS: 영업이익", 19),
            ("CIS: 당기순이익", 16),
        ]);
        assert_eq!(
            scoring_statement_layout(&securities),
            StatementLayout::Financial
        );
        let separate_bank = lines(&[
            ("BS: 자산총계", 764),
            ("BS: 자본총계", 67),
            ("CIS: I. 영업수익", 30),
            ("CIS: 2. 수수료수익", 3),
            ("CIS: Ⅲ. 금융자산신용손실충당금전입액", -1),
            ("CIS: IV. 영업이익", 6),
            ("CIS: IX. 당기순이익", 5),
        ]);
        assert_eq!(
            scoring_statement_layout(&separate_bank),
            StatementLayout::Financial
        );
        let single_signal = lines(&[
            ("BS: 자산총계", 7_000),
            ("BS: 자본총계", 500),
            ("BS: 예수부채", 5_000),
            ("IS: 순이자이익", 120),
            ("IS: 영업이익", 60),
            ("IS: 당기순이익", 40),
        ]);
        assert_eq!(
            scoring_statement_layout(&single_signal),
            StatementLayout::General
        );
    }

    #[test]
    fn credit_loss_names_rewritten_as_profit_or_loss_still_count_once() {
        let renamed = lines(&[
            ("BS: 자산총계", 1_500),
            ("BS: 지배주주지분", 133),
            ("CIS: 수수료수익", 25),
            ("CIS: 신용이익(손실)충당금전입액", 2),
            ("CIS: 영업이익", 19),
            ("CIS: 당기순이익", 16),
        ]);
        assert_eq!(
            scoring_statement_layout(&renamed),
            StatementLayout::Financial
        );
        let separate_bank = lines(&[
            ("BS: 자산총계", 764),
            ("BS: 자본총계", 67),
            ("CIS: 2. 수수료수익", 3),
            ("CIS: Ⅲ. 금융자산신용이익(손실)충당금전입액", 1),
            ("CIS: IV. 영업이익", 6),
            ("CIS: IX. 당기순이익", 5),
        ]);
        assert_eq!(
            scoring_statement_layout(&separate_bank),
            StatementLayout::Financial
        );
        let both_spellings = lines(&[
            ("BS: 자산총계", 7_000),
            ("BS: 자본총계", 500),
            ("IS: 신용손실충당금전입액", -3),
            ("IS: 신용이익(손실)충당금전입액", 2),
            ("IS: 영업이익", 60),
            ("IS: 당기순이익", 40),
        ]);
        assert_eq!(
            scoring_statement_layout(&both_spellings),
            StatementLayout::General
        );
    }
}
