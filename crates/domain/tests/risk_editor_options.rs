#[cfg(test)]
mod tests {
    use domain::{
        AcquisitionPrice, BuyingPower, CommonShare, Currency, DisplayInstrumentName,
        ExcludedSecurityType, ExclusionDecision, Exclusions, Holding, HoldingObservation,
        InstrumentId, InvestorProfile, KoreanMasterDetail, LiquidationTrading, ListingStatus,
        MasterCode, MasterInstrument, MasterInstrumentFacts, MasterInstrumentRow,
        MasterSecurityType, Money, Nanosecond, NonCommonShareExclusion, NumericInput, NxtTrading,
        OffsetSeconds, OrderPermission, Policy, PolicyBuyDecision, PolicyCandidate,
        PolicyViolation, Portfolio, PortfolioValuation, ProposalLifetime, Quantity, Ratio,
        ReportedHolding, ResolvedOrderInstrument, RiskAppetite, RiskSettings,
        SavedMarketOrderSetting, SectorAssignments, SectorCatalog, SectorComposition, SectorDepth,
        SectorId, SectorMetadataRow, SectorStockRow, SpanSeconds, Symbol, Timestamp,
        TradingSuspension, UnixSeconds, WeightCaps, sector_assignment_from_compositions,
    };

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    fn krw(text: &str) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), Currency::Krw).expect("금액")
    }

    fn usd(text: &str) -> Money {
        Money::parse(&NumericInput::try_new(text).expect("입력"), Currency::Usd).expect("금액")
    }

    fn master_row(symbol: &str, common_share: CommonShare) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new(symbol).expect("코드"),
            instrument_id: InstrumentId::try_new(&format!("kr-{symbol}")).expect("식별자"),
            name: DisplayInstrumentName::try_new("예시전자").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: at(1_700_000_000),
        })
        .expect("마스터")
    }

    fn holding(instrument: ResolvedOrderInstrument, value: &str) -> Holding {
        Holding::new(
            instrument,
            Quantity::parse(&NumericInput::try_new("1").expect("수량")).expect("수량"),
            AcquisitionPrice::try_new(krw("50000")).expect("원가"),
            HoldingObservation::new(
                None,
                Some(
                    ReportedHolding::new(
                        krw(value),
                        krw("0"),
                        Ratio::parse(&NumericInput::try_new("0").expect("입력")).expect("비율"),
                    )
                    .expect("평가"),
                ),
                at(1_700_000_000),
            ),
        )
        .expect("보유")
    }

    fn valuation(rows: Vec<Holding>, cash: &str) -> PortfolioValuation {
        Portfolio::new(
            rows,
            BuyingPower::new(krw(cash), at(1_700_000_000)),
            BuyingPower::new(usd("0"), at(1_700_000_000)),
        )
        .expect("포트폴리오")
        .evaluate(None)
    }

    fn assignments_for(masters: &[MasterInstrument]) -> SectorAssignments {
        let now = at(1_700_000_000);
        let sector = SectorId::try_new("semiconductors").expect("섹터");
        let catalog = SectorCatalog::from_response(
            vec![SectorMetadataRow {
                id: sector.clone(),
                name: DisplayInstrumentName::try_new("반도체").expect("이름"),
                depth: SectorDepth::Major,
                parent: None,
            }],
            now,
        )
        .expect("카탈로그");
        let rows = masters
            .iter()
            .map(|master| SectorStockRow {
                symbol: master.row().symbol.clone(),
                currency: Currency::Krw,
                market_capitalization: Some(NumericInput::try_new("100000").expect("입력")),
                trading_amount: None,
            })
            .collect();
        let composition = SectorComposition::from_stocks_response(
            sector,
            *masters[0].quote_instrument().expect("시세").market(),
            rows,
            now,
        )
        .expect("구성");
        let assigned = masters
            .iter()
            .map(|master| {
                sector_assignment_from_compositions(
                    master,
                    &catalog,
                    std::slice::from_ref(&composition),
                )
                .expect("배정")
            })
            .collect();
        SectorAssignments::try_new(assigned).expect("배정 목록")
    }

    #[test]
    fn non_common_share_exclusion_blocks_preferred_buy_and_allows_common_share() {
        let common = master_row("005930", CommonShare::Common);
        let preferred = master_row("005935", CommonShare::Other);
        let masters = vec![common.clone(), preferred.clone()];
        let facts = MasterInstrumentFacts::try_new(masters.clone())
            .expect("목록")
            .policy_security_facts();
        let common_resolved = common.order_instrument().expect("보통주");
        let preferred_resolved = preferred.order_instrument().expect("우선주");
        let assignments = assignments_for(&masters);
        let exclusions = Exclusions::try_new(Vec::new(), Vec::new())
            .expect("제외")
            .with_non_common_shares(NonCommonShareExclusion::Exclude);
        assert_eq!(
            exclusions.common_share_decision(CommonShare::Other),
            ExclusionDecision::Excluded
        );
        assert_eq!(
            exclusions.common_share_decision(CommonShare::Common),
            ExclusionDecision::Included
        );
        let policy = Policy::new(InvestorProfile::default().with_exclusions(exclusions));
        let cash_only = valuation(Vec::new(), "10000000");
        let preferred_buy =
            PolicyCandidate::new(&preferred_resolved, krw("1000000")).expect("우선주 매수");
        assert_eq!(
            policy.check_buy(&cash_only, &assignments, &facts, &preferred_buy),
            PolicyBuyDecision::Block(PolicyViolation::ExcludedNonCommonShare)
        );
        let common_buy =
            PolicyCandidate::new(&common_resolved, krw("1000000")).expect("보통주 매수");
        assert_eq!(
            policy.check_buy(&cash_only, &assignments, &facts, &common_buy),
            PolicyBuyDecision::Pass
        );
        let held_valuation = valuation(vec![holding(preferred_resolved, "50000")], "10000000");
        let findings = policy
            .check_current(&held_valuation, &assignments, &facts)
            .expect("점검");
        assert!(findings.contains(&PolicyViolation::ExcludedNonCommonShare));
    }

    #[test]
    fn non_common_share_include_default_does_not_block_preferred_and_risk_lifetime_updates() {
        let exclusions =
            Exclusions::try_new(Vec::new(), vec![ExcludedSecurityType::Etf]).expect("기본");
        assert_eq!(
            exclusions.non_common_shares(),
            NonCommonShareExclusion::Include
        );
        assert_eq!(
            exclusions.common_share_decision(CommonShare::Other),
            ExclusionDecision::Included
        );
        let five_min = ProposalLifetime::try_new(SpanSeconds::new(300)).expect("5분");
        let base = RiskSettings::new(
            OrderPermission::Disabled,
            SavedMarketOrderSetting::Disabled,
            domain::HoursPermissionState::Disabled,
            WeightCaps::default(),
            RiskAppetite::Neutral,
        );
        assert_eq!(base.proposal_lifetime(), ProposalLifetime::default());
        let updated = base.with_proposal_lifetime(five_min);
        assert_eq!(updated.proposal_lifetime(), five_min);
        assert_ne!(base, updated);
    }
}
