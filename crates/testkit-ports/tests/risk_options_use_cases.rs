#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    use application::{
        ChangeRiskSettings, DeliveryReport, EventBusBuilder, InvestorProfileRequest,
        RiskChangeConfirmation, RiskSettingsChangeOutcome, SettingsRepository,
        UpdateInvestorProfile,
    };
    use domain::{
        ExcludedSecurityType, Exclusions, HorizonSelection, HoursPermissionState, InvestorProfile,
        NonCommonShareExclusion, OrderPermission, ProposalLifetime, RiskAppetite, RiskSettings,
        SavedMarketOrderSetting, SpanSeconds, WeightCaps,
    };
    use testkit_ports::ScriptedPresence;
    use testkit_ports::memory::{MemoryReply, MemorySettingsRepository};

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut context = Context::from_waker(Waker::noop());
        let mut pinned = Box::pin(future);
        loop {
            match Pin::as_mut(&mut pinned).poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

    fn memory_settings() -> MemorySettingsRepository {
        let repository = MemorySettingsRepository::default();
        for _ in 0_u8..8_u8 {
            repository.script_profile().push(MemoryReply::Memory);
            repository.script_risk_settings().push(MemoryReply::Memory);
            repository.script_store_profile().push(MemoryReply::Memory);
            repository
                .script_store_risk_settings()
                .push(MemoryReply::Memory);
        }
        repository
    }

    #[test]
    fn update_investor_profile_and_risk_settings_preserve_non_common_and_lifetime() {
        let repository = memory_settings();
        let presence = ScriptedPresence::new([], [RiskChangeConfirmation::Confirmed]);
        let events = EventBusBuilder::default().build();
        let exclusions = Exclusions::try_new(Vec::new(), vec![ExcludedSecurityType::Etf])
            .expect("제외")
            .with_non_common_shares(NonCommonShareExclusion::Exclude);
        let request = InvestorProfileRequest {
            horizon: HorizonSelection::WeeksToMonths,
            risk_appetite: RiskAppetite::Neutral,
            exclusions,
            weight_caps: WeightCaps::default(),
        };
        let profile_outcome =
            block_on(UpdateInvestorProfile::new(&repository, &presence, &events).execute(request))
                .expect("프로필 저장");
        assert_eq!(
            profile_outcome,
            RiskSettingsChangeOutcome::Changed(DeliveryReport::default())
        );

        let five_min = ProposalLifetime::try_new(SpanSeconds::new(300)).expect("5분");
        let requested_risk = RiskSettings::new(
            OrderPermission::Disabled,
            SavedMarketOrderSetting::Disabled,
            HoursPermissionState::Disabled,
            WeightCaps::default(),
            RiskAppetite::Neutral,
        )
        .with_proposal_lifetime(five_min);
        let risk_outcome = block_on(
            ChangeRiskSettings::new(&repository, &presence, &events).execute(requested_risk),
        )
        .expect("위험 설정 저장");
        assert_eq!(
            risk_outcome,
            RiskSettingsChangeOutcome::Changed(DeliveryReport::default())
        );

        let stored_profile = block_on(repository.profile())
            .expect("조회")
            .expect("저장됨");
        assert_eq!(
            stored_profile.exclusions().non_common_shares(),
            NonCommonShareExclusion::Exclude
        );
        let stored_risk = block_on(repository.risk_settings())
            .expect("위험 조회")
            .expect("저장됨");
        assert_eq!(stored_risk.proposal_lifetime(), five_min);
        assert_eq!(
            stored_profile.horizon().selection(),
            InvestorProfile::default().horizon().selection()
        );
    }
}
