#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use application::{AiRunId, EventBusBuilder, ToolName};
    use domain::{
        EstimateAssignments, Exclusions, InvestorProfile, Nanosecond, NonCommonShareExclusion,
        OffsetSeconds, Timestamp, UnixSeconds,
    };
    use mcp_server::{
        EstimateToolPorts, ToolInvocation, ToolRegistry, register_estimate_tools,
        validate_arguments_against_schema,
    };
    use serde_json::{Map, Value, json};
    use testkit_ports::SteppedClock;
    use testkit_ports::memory::MemorySignalEvaluationRepository;
    use testkit_ports::system_fakes::MemoryToolCallLedger;
    use testkit_ports::tool_read_fakes::{
        FixedEstimateAssignments, FixedEstimateRunContext, FixedProfileSource,
        FixedScorecardObservations,
    };

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("테스트 런타임")
    }

    fn registry_with_profile(profile: Option<InvestorProfile>) -> ToolRegistry {
        let now = Timestamp::from_parts(
            UnixSeconds::new(1_760_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각");
        let ports = Arc::new(EstimateToolPorts {
            assignments: Arc::new(FixedEstimateAssignments::new(EstimateAssignments::default())),
            submissions: Arc::new(MemorySignalEvaluationRepository::new(
                EstimateAssignments::default(),
            )),
            history: Arc::new(MemoryToolCallLedger::recording()),
            context: Arc::new(FixedEstimateRunContext(Err(
                application::SystemPortError::new(
                    application::SystemPort::Repository,
                    application::SystemFailure::Unavailable(application::RetryDelay::Unknown),
                ),
            ))),
            settings: Arc::new(FixedProfileSource(Ok(profile))),
            observations: Arc::new(FixedScorecardObservations(Ok(Vec::new()))),
            clock: Arc::new(SteppedClock::new(now)),
            events: Arc::new(EventBusBuilder::default().build()),
        });
        let mut registry = ToolRegistry::new();
        register_estimate_tools(&mut registry, &ports).expect("도구 등록");
        registry
    }

    async fn call_profile(registry: &ToolRegistry) -> Value {
        let name = ToolName::try_new("get_profile").expect("도구명");
        let (spec, tool) = registry.get(&name).expect("등록됨");
        let arguments = Map::new();
        validate_arguments_against_schema(&arguments, spec.input_schema()).expect("스키마");
        let run = AiRunId::try_new("run-profile").expect("실행");
        tool.invoke(ToolInvocation {
            run_id: &run,
            arguments: &arguments,
        })
        .await
        .expect("프로필 응답")
    }

    #[test]
    fn get_profile_reports_non_common_shares_exclusion_state() {
        runtime().block_on(async {
            let default_registry = registry_with_profile(None);
            let default_profile = call_profile(&default_registry).await;
            assert_eq!(default_profile["source"], json!("default"));
            assert_eq!(default_profile["non_common_shares"], json!("included"));

            let exclusions = Exclusions::try_new(Vec::new(), Vec::new())
                .expect("제외")
                .with_non_common_shares(NonCommonShareExclusion::Exclude);
            let saved = InvestorProfile::default().with_exclusions(exclusions);
            let saved_registry = registry_with_profile(Some(saved));
            let saved_profile = call_profile(&saved_registry).await;
            assert_eq!(saved_profile["source"], json!("saved"));
            assert_eq!(saved_profile["non_common_shares"], json!("excluded"));
        });
    }
}
