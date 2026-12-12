#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use application::ToolName;
    use mcp_server::{
        McpTool, ToolAccessKind, ToolFuture, ToolInvocation, ToolRegistry, ToolSpec,
        build_object_schema,
    };
    use serde_json::{Map, json};

    struct StubTool {
        spec: ToolSpec,
    }

    impl StubTool {
        fn new(name: &str, access: ToolAccessKind) -> Self {
            let spec = ToolSpec::try_new(
                ToolName::try_new(name).expect("도구 이름"),
                "Stub tool for read-only registry verification.",
                access,
                build_object_schema(Map::new(), &[]),
                None,
            )
            .expect("도구 사양");
            Self { spec }
        }
    }

    impl McpTool for StubTool {
        fn spec(&self) -> ToolSpec {
            self.spec.clone()
        }

        fn invoke<'a>(&'a self, _invocation: ToolInvocation<'a>) -> ToolFuture<'a> {
            Box::pin(async move { Ok(json!({ "ok": true })) })
        }
    }

    fn names(registry: &ToolRegistry) -> Vec<String> {
        registry
            .tool_names()
            .iter()
            .map(|name| name.as_str().to_owned())
            .collect()
    }

    #[test]
    fn read_only_view_drops_every_state_changing_tool_and_keeps_the_budget() {
        let mut registry = ToolRegistry::new();
        for (name, access) in [
            ("get_thesis", ToolAccessKind::ReadOnly),
            ("update_thesis", ToolAccessKind::StateChanging),
            ("request_web_research", ToolAccessKind::StateChanging),
            ("get_quote", ToolAccessKind::ReadOnly),
        ] {
            registry
                .register(Arc::new(StubTool::new(name, access)))
                .expect("등록");
        }
        let view = registry.read_only();
        assert_eq!(names(&view), vec!["get_quote", "get_thesis"]);
        assert_eq!(view.budget(), registry.budget());
        assert!(
            view.get(&ToolName::try_new("update_thesis").expect("이름"))
                .is_none()
        );
        assert_eq!(
            names(&registry),
            vec![
                "get_quote",
                "get_thesis",
                "request_web_research",
                "update_thesis"
            ]
        );
    }
}
