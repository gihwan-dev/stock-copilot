#[cfg(test)]
mod tests {
    use ai_codex::{
        CodexActivation, CodexAnalysisProfile, CodexApiKeyEnv, CodexHostEnvironment,
        CodexMcpAttachment, CodexPreflightCancel, CodexProvider, CodexProviderConfig,
        CodexWarmOutcome,
    };
    use application::{
        AiProvider, AiRunId, AnalysisPrompt, CliVersion, CliVersionSource, IsolationCheck,
        ModelName, ModelSelection, ReasoningEffort, RunInput, RunKind, RunPurpose, RunSpec,
        SecretValue,
    };
    use serde_json::json;
    use std::collections::BTreeSet;
    use std::fs;
    use std::future::Future;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::task::{Context, Poll, Waker};

    fn run_ready<F: Future>(future: F) -> F::Output {
        let mut pinned = std::pin::pin!(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("codex future should resolve synchronously"),
        }
    }

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1_u64);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1_u64, Ordering::Relaxed);
            let dir = PathBuf::from("/tmp")
                .join(format!("sc-codex-ver-{}-{seq}-{label}", std::process::id()));
            fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _removed = fs::remove_dir_all(&self.0);
        }
    }

    fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, body).expect("write script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755_u32)).expect("chmod");
        path
    }

    fn make_provider(dir: &Path, script: &Path) -> CodexProvider {
        let work_root = dir.join("work");
        fs::create_dir_all(&work_root).expect("work root");
        let env = CodexHostEnvironment::new(
            dir.to_string_lossy().into_owned(),
            String::from("/usr/bin:/bin"),
            String::from("tester"),
            CodexApiKeyEnv::Absent,
        );
        let profile = CodexAnalysisProfile {
            expected_mcp_server: String::from("stock"),
            analysis_tools: BTreeSet::from([String::from("get_portfolio")]),
            mcp_server_config: json!({}),
        };
        let config = CodexProviderConfig::new(
            script.to_path_buf(),
            work_root,
            env,
            profile,
            ModelName::try_new("gpt-6.1-sol").expect("model"),
        )
        .with_activation(CodexActivation::S09Passed)
        .with_initialize_handshake();
        CodexProvider::new(config)
    }

    #[test]
    fn codex_provider_records_cli_version_from_thread_start() {
        let dir = TempDirGuard::new("capture");
        let script = write_script(
            dir.path(),
            "fake-codex.sh",
            concat!(
                "#!/bin/sh\n",
                "IFS= read -r l1\n",
                "printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":{\"userAgent\":\"codex/0.167.1\"}}'\n",
                "IFS= read -r l2\n",
                "IFS= read -r l3\n",
                "printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"sandbox\":{\"type\":\"readOnly\",\"networkAccess\":false},\"instructionSources\":[],\"multiAgentMode\":false,\"cliVersion\":\"0.167.1\",\"model\":\"gpt-6.1-sol\"}}'\n",
                "IFS= read -r l4\n",
                "printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"data\":[{\"name\":\"stock\",\"runtimeStatus\":\"connected\",\"tools\":[{\"name\":\"get_portfolio\"}]}]}}'\n",
                "while IFS= read -r _hold; do :; done\n",
            ),
        );
        let provider = make_provider(dir.path(), &script);
        assert_eq!(run_ready(provider.observed_version()), None);

        let check = run_ready(provider.verify_isolation(RunKind::Analysis)).expect("verify");
        assert_eq!(check, IsolationCheck::Passed);
        assert_eq!(
            run_ready(provider.observed_version()),
            Some(CliVersion::try_new("0.167.1").expect("version"))
        );
    }

    #[test]
    fn codex_provider_records_cli_version_from_warm_prewarm_handshake() {
        let dir = TempDirGuard::new("warm-capture");
        let script = write_script(
            dir.path(),
            "fake-codex-warm.sh",
            concat!(
                "#!/bin/sh\n",
                "IFS= read -r l1\n",
                "printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":{\"userAgent\":\"codex/0.168.0\"}}'\n",
                "IFS= read -r l2\n",
                "IFS= read -r l3\n",
                "printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"sandbox\":{\"type\":\"readOnly\",\"networkAccess\":false},\"instructionSources\":[],\"multiAgentMode\":false,\"cliVersion\":\"0.168.0\",\"model\":\"gpt-6.1-sol\"}}'\n",
                "IFS= read -r l4\n",
                "printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"data\":[{\"name\":\"stock\",\"runtimeStatus\":\"connected\",\"tools\":[{\"name\":\"get_portfolio\"}]}]}}'\n",
                "while IFS= read -r _hold; do :; done\n",
            ),
        );
        let provider = make_provider(dir.path(), &script);
        assert_eq!(run_ready(provider.observed_version()), None);

        let spec = RunSpec::new(
            AiRunId::try_new("codex-warm-ver-1").expect("run id"),
            RunInput::Analysis(AnalysisPrompt::try_new("prewarm").expect("prompt")),
            ModelSelection::Default,
            ReasoningEffort::High,
            RunPurpose::Chat,
        );
        let attachment = CodexMcpAttachment::new(
            json!({"command": "/tmp/mcp-bridge", "args": ["--socket", "/tmp/fake.sock"]}),
            SecretValue::new(b"test-codex-token-secret".to_vec()),
        );
        let outcome = provider
            .prewarm_chat_attached_with_cancel(&spec, attachment, &CodexPreflightCancel::new())
            .expect("warm prewarm");
        let CodexWarmOutcome::Ready(session) = outcome else {
            panic!("expected ready warm session");
        };
        assert_eq!(
            run_ready(provider.observed_version()),
            Some(CliVersion::try_new("0.168.0").expect("version"))
        );
        session.shutdown();
    }
}
