#[cfg(test)]
mod tests {
    use ai_codex::{
        CodexActivation, CodexAnalysisProfile, CodexApiKeyEnv, CodexHostEnvironment,
        CodexMcpAttachment, CodexProvider, CodexProviderConfig,
    };
    use application::{
        AiRunId, AnalysisPrompt, InformationError, ModelName, ModelSelection, ReasoningEffort,
        RunInput, RunPurpose, RunSpec, SecretValue,
    };
    use serde_json::json;
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1_u64);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1_u64, Ordering::Relaxed);
            let dir = PathBuf::from("/tmp").join(format!(
                "sc-codex-leader-exit-{}-{seq}-{label}",
                std::process::id()
            ));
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

    fn pause_ms(ms: u64) {
        let (_tx, rx) = std::sync::mpsc::channel::<()>();
        match rx.recv_timeout(std::time::Duration::from_millis(ms)) {
            Ok(()) | Err(_) => {}
        }
    }

    fn pid_is_alive_or_zombie(pid: u32) -> bool {
        std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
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

    fn attachment() -> CodexMcpAttachment {
        CodexMcpAttachment::new(
            json!({"command": "/tmp/mcp-bridge", "args": ["--socket", "/tmp/fake.sock"]}),
            SecretValue::new(b"test-codex-token-secret".to_vec()),
        )
    }

    fn chat_spec(run_id: &str) -> RunSpec {
        RunSpec::new(
            AiRunId::try_new(run_id).expect("run id"),
            RunInput::Analysis(AnalysisPrompt::try_new("prewarm").expect("prompt")),
            ModelSelection::Default,
            ReasoningEffort::High,
            RunPurpose::Chat,
        )
    }

    fn init_result_line() -> &'static str {
        r#"{"jsonrpc":"2.0","id":0,"result":{"userAgent":"codex-test/1.0"}}"#
    }

    fn thread_start_result_line() -> &'static str {
        r#"{"jsonrpc":"2.0","id":1,"result":{"sandbox":{"type":"readOnly","networkAccess":false},"instructionSources":[],"multiAgentMode":false,"cliVersion":"0.167.1","model":"gpt-6.1-sol"}}"#
    }

    fn mcp_status_line() -> &'static str {
        r#"{"jsonrpc":"2.0","id":2,"result":{"data":[{"name":"stock","runtimeStatus":"connected","tools":[{"name":"get_portfolio"}]}]}}"#
    }

    #[test]
    fn a_prewarm_whose_leader_exits_before_the_last_check_clears_the_member_it_left() {
        let dir = TempDirGuard::new("preflight");
        let member_file = dir.path().join("member.pid");
        let leader_gone = dir.path().join("leader-gone.fifo");
        let body = format!(
            "#!/bin/sh\nIFS= read -r l1\nprintf '%s\\n' '{}'\nIFS= read -r l2\nIFS= read -r l3\nprintf '%s\\n' '{}'\nIFS= read -r l4\nsleep 30 </dev/null >/dev/null 2>&1 &\necho $! > '{}'\nmkfifo '{fifo}'\n( IFS= read -r _until_leader_exits < '{fifo}'; printf '%s\\n' '{}' ) &\nexec 3> '{fifo}'\nexit 0\n",
            init_result_line(),
            thread_start_result_line(),
            member_file.display(),
            mcp_status_line(),
            fifo = leader_gone.display(),
        );
        let script = dir.path().join("leaves-member.sh");
        fs::write(&script, body).expect("write script");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755_u32)).expect("chmod");
        let provider = make_provider(dir.path(), &script);

        let outcome =
            provider.prewarm_chat_attached(&chat_spec("codex-leader-gone-pw"), attachment());

        let Err(InformationError::Unavailable(_)) = outcome else {
            panic!("a prewarm whose leader already exited is unavailable");
        };
        let member: u32 = fs::read_to_string(&member_file)
            .expect("member pid file")
            .trim()
            .parse()
            .expect("member pid");
        let mut remaining_polls = 1_000_u32;
        while pid_is_alive_or_zombie(member) && remaining_polls > 0_u32 {
            remaining_polls = remaining_polls.saturating_sub(1_u32);
            pause_ms(10_u64);
        }
        assert!(
            !pid_is_alive_or_zombie(member),
            "the member left by the exited leader is cleared"
        );
    }
}
