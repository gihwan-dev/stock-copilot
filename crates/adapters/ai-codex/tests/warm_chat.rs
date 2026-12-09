#[cfg(test)]
mod tests {
    use ai_codex::{
        CODEX_WARM_MAX_AGE_SECONDS, CodexActivation, CodexAnalysisProfile, CodexApiKeyEnv,
        CodexHostEnvironment, CodexMcpAttachment, CodexProvider, CodexProviderConfig,
        CodexSpawnedPidNotice, CodexWarmLiveness, CodexWarmOutcome,
    };
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, ChatHistory, ChatMessage,
        ChatRole, CollectionQuery, InformationError, IsolationCheck, IsolationFailure, ModelName,
        ModelSelection, ReasoningEffort, RunInput, RunPurpose, RunSpec, SecretValue,
    };
    use domain::UntrustedText;
    use serde_json::json;
    use std::collections::BTreeSet;
    use std::fs;
    use std::future::Future;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, RwLock};
    use std::task::{Context, Poll, Waker};

    fn run_ready<F: Future>(future: F) -> F::Output {
        let mut pinned = std::pin::pin!(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("codex stream future should resolve synchronously"),
        }
    }

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1_u64);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1_u64, Ordering::Relaxed);
            let dir = PathBuf::from("/tmp").join(format!(
                "sc-codex-warm-{}-{seq}-{label}",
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

    fn attachment(pids: Arc<RwLock<Vec<u32>>>) -> CodexMcpAttachment {
        CodexMcpAttachment::new(
            json!({"command": "/tmp/mcp-bridge", "args": ["--socket", "/tmp/fake.sock"]}),
            SecretValue::new(b"test-codex-token-secret".to_vec()),
        )
        .with_spawned_notice(CodexSpawnedPidNotice::new(move |pid| {
            if let Some(found) = pid {
                pids.write().expect("pids").push(*found.as_u32());
            }
        }))
    }

    fn chat_spec(run_id: &str, text: &str) -> RunSpec {
        RunSpec::new(
            AiRunId::try_new(run_id).expect("run id"),
            RunInput::Analysis(AnalysisPrompt::try_new(text).expect("prompt")),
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

    fn mcp_status_line(status: &str) -> String {
        format!(
            r#"{{"jsonrpc":"2.0","id":2,"result":{{"data":[{{"name":"stock","runtimeStatus":"{status}","tools":[{{"name":"get_portfolio"}}]}}]}}}}"#
        )
    }

    fn collect_warm_stream(stream: &mut ai_codex::CodexEventStream) -> (Vec<String>, bool) {
        let mut texts = Vec::new();
        let mut saw_isolation = false;
        while let Some(event) = run_ready(stream.next()).expect("next") {
            match event {
                AiEvent::TextDelta(chunk) => texts.push(chunk.as_untrusted_str().to_owned()),
                AiEvent::IsolationChecked(_) => saw_isolation = true,
                AiEvent::ToolCall { .. }
                | AiEvent::WebSearch { .. }
                | AiEvent::TokenUsage(_)
                | AiEvent::Quota(_)
                | AiEvent::RateLimited { .. }
                | AiEvent::ModelRerouted(_)
                | AiEvent::ActualModel(_)
                | AiEvent::McpUnavailable
                | AiEvent::Unknown(_) => {}
            }
        }
        (texts, saw_isolation)
    }

    fn pause_ms(ms: u64) {
        let (_tx, rx) = std::sync::mpsc::channel::<()>();
        match rx.recv_timeout(std::time::Duration::from_millis(ms)) {
            Ok(()) | Err(_) => {}
        }
    }

    fn reuse_script_body(spawns_file: &Path, stdin_log: &Path) -> String {
        format!(
            "#!/bin/sh\necho $$ >> \"{}\"\nIFS= read -r l1\necho \"$l1\" >> \"{}\"\nprintf '%s\\n' '{}'\nIFS= read -r l2\necho \"$l2\" >> \"{}\"\nIFS= read -r l3\necho \"$l3\" >> \"{}\"\nprintf '%s\\n' '{}'\nIFS= read -r l4\necho \"$l4\" >> \"{}\"\nprintf '%s\\n' '{}'\nIFS= read -r turn_req\necho \"$turn_req\" >> \"{}\"\nprintf '%s\\n' '{{\"jsonrpc\":\"2.0\",\"method\":\"item/agentMessage/delta\",\"params\":{{\"delta\":\"코덱스 예열 응답\"}}}}'\nprintf '%s\\n' '{{\"jsonrpc\":\"2.0\",\"method\":\"turn/completed\",\"params\":{{\"status\":\"completed\",\"model\":\"gpt-6.1-sol\"}}}}'\n",
            spawns_file.display(),
            stdin_log.display(),
            init_result_line(),
            stdin_log.display(),
            stdin_log.display(),
            thread_start_result_line(),
            stdin_log.display(),
            mcp_status_line("connected"),
            stdin_log.display(),
        )
    }

    #[test]
    fn codex_prewarm_reuses_app_server_handles_initialize_and_cleans_work_dir() {
        const {
            assert!(CODEX_WARM_MAX_AGE_SECONDS <= 300_u64);
        }
        let dir = TempDirGuard::new("reuse");
        let spawns_file = dir.path().join("spawns.log");
        let stdin_log = dir.path().join("stdin.log");
        let script_body = reuse_script_body(&spawns_file, &stdin_log);
        let script = write_script(dir.path(), "fake-codex.sh", &script_body);
        let provider = make_provider(dir.path(), &script);
        let pids = Arc::new(RwLock::new(Vec::new()));
        let CodexWarmOutcome::Ready(session) = provider
            .prewarm_chat_attached(
                &chat_spec("codex-pw-1", "prewarm"),
                attachment(Arc::clone(&pids)),
            )
            .expect("prewarm")
        else {
            panic!("expected ready codex warm session");
        };
        assert_eq!(pids.read().expect("pids").len(), 1_usize);
        assert_eq!(session.liveness(), CodexWarmLiveness::Alive);
        let work_dir = session.work_dir().expect("work dir");
        assert_eq!(
            fs::metadata(&work_dir).expect("meta").permissions().mode() & 0o777_u32,
            0o700_u32
        );
        let history = ChatHistory::new(vec![ChatMessage::new(
            ChatRole::Assistant,
            UntrustedText::try_new("이전 답변").expect("prev"),
        )]);
        let message = UntrustedText::try_new("오늘 시장 어때").expect("msg");
        let mut stream = provider
            .send_on_warm(
                session,
                &chat_spec("codex-turn-1", "오늘 시장 어때"),
                &history,
                &message,
            )
            .expect("send on warm");
        let (texts, saw_isolation) = collect_warm_stream(&mut stream);
        assert!(!saw_isolation, "warm stream skips duplicate isolation");
        assert_eq!(texts, vec![String::from("코덱스 예열 응답")]);
        assert_eq!(
            fs::read_to_string(&spawns_file)
                .expect("spawns")
                .lines()
                .count(),
            1_usize
        );
        let stdin_captured = fs::read_to_string(&stdin_log).expect("stdin");
        assert!(stdin_captured.contains("\"method\":\"initialize\""));
        assert!(stdin_captured.contains("\"method\":\"thread/start\""));
        assert!(stdin_captured.contains("\"method\":\"mcpServerStatus/list\""));
        assert!(stdin_captured.contains("\"method\":\"turn/start\""));
        assert!(stdin_captured.contains("<conversation_history>"));
        assert!(!work_dir.exists(), "0700 work dir removed after completion");
    }

    #[test]
    fn codex_prewarm_rejects_collection_and_bad_isolation() {
        let dir = TempDirGuard::new("reject");
        let reject_body = format!(
            "#!/bin/sh\nIFS= read -r l1\nIFS= read -r l2\nIFS= read -r l3\nprintf '%s\\n' '{}'\nIFS= read -r l4\nprintf '%s\\n' '{}'\n",
            thread_start_result_line(),
            mcp_status_line("failed"),
        );
        let reject_script = write_script(dir.path(), "codex-reject.sh", &reject_body);
        let reject_provider = make_provider(dir.path(), &reject_script);

        let collection_spec = RunSpec::new(
            AiRunId::try_new("codex-col").expect("id"),
            RunInput::Collection(CollectionQuery::CodeTopics {
                instruments: Vec::new(),
                topics: Vec::new(),
            }),
            ModelSelection::Default,
            ReasoningEffort::Default,
            RunPurpose::WebCollection,
        );
        let col_res = reject_provider.prewarm_chat_attached(
            &collection_spec,
            attachment(Arc::new(RwLock::new(Vec::new()))),
        );
        let Err(InformationError::InvalidResponse(_)) = col_res else {
            panic!("expected invalid response for collection");
        };

        let rejected = reject_provider
            .prewarm_chat_attached(
                &chat_spec("codex-rej", "prewarm"),
                attachment(Arc::new(RwLock::new(Vec::new()))),
            )
            .expect("rejected");
        let CodexWarmOutcome::Rejected(IsolationCheck::Rejected(IsolationFailure::McpServers)) =
            rejected
        else {
            panic!("expected McpServers rejection");
        };
        assert_eq!(
            fs::read_dir(dir.path().join("work")).expect("read").count(),
            0_usize
        );
    }

    #[test]
    fn codex_warm_handles_interrupt_shutdown_and_dead_process() {
        let dir = TempDirGuard::new("lifecycle");
        let wait_body = format!(
            "#!/bin/sh\nIFS= read -r l1\nprintf '%s\\n' '{}'\nIFS= read -r l2\nIFS= read -r l3\nprintf '%s\\n' '{}'\nIFS= read -r l4\nprintf '%s\\n' '{}'\nIFS= read -r turn\nsleep 30\n",
            init_result_line(),
            thread_start_result_line(),
            mcp_status_line("connected"),
        );
        let wait_provider =
            make_provider(dir.path(), &write_script(dir.path(), "w.sh", &wait_body));

        let CodexWarmOutcome::Ready(int_session) = wait_provider
            .prewarm_chat_attached(
                &chat_spec("codex-int-pw", "prewarm"),
                attachment(Arc::new(RwLock::new(Vec::new()))),
            )
            .expect("prewarm")
        else {
            panic!("ready");
        };
        let int_dir = int_session.work_dir().expect("dir");
        let int_run = AiRunId::try_new("codex-int-turn").expect("id");
        let mut stream = wait_provider
            .send_on_warm(
                int_session,
                &chat_spec(int_run.as_str(), "wait"),
                &ChatHistory::new(Vec::new()),
                &UntrustedText::try_new("wait").expect("msg"),
            )
            .expect("send");
        run_ready(wait_provider.interrupt(&int_run)).expect("interrupt");
        while let Ok(Some(_)) = run_ready(stream.next()) {}
        assert!(!int_dir.exists(), "interrupted work dir cleaned");

        let CodexWarmOutcome::Ready(shut_session) = wait_provider
            .prewarm_chat_attached(
                &chat_spec("codex-shut-pw", "prewarm"),
                attachment(Arc::new(RwLock::new(Vec::new()))),
            )
            .expect("prewarm")
        else {
            panic!("ready");
        };
        let shut_dir = shut_session.work_dir().expect("dir");
        shut_session.shutdown();
        assert!(!shut_dir.exists(), "shutdown removes 0700 work dir");
    }

    #[test]
    fn codex_warm_detects_dead_process_and_cleans_work_dir() {
        let dir = TempDirGuard::new("dead");
        let dying_body = format!(
            "#!/bin/sh\nIFS= read -r l1\nprintf '%s\\n' '{}'\nIFS= read -r l2\nIFS= read -r l3\nprintf '%s\\n' '{}'\nIFS= read -r l4\nprintf '%s\\n' '{}'\nsleep 0.05\nexit 0\n",
            init_result_line(),
            thread_start_result_line(),
            mcp_status_line("connected"),
        );
        let dying_provider =
            make_provider(dir.path(), &write_script(dir.path(), "die.sh", &dying_body));
        let CodexWarmOutcome::Ready(dying_session) = dying_provider
            .prewarm_chat_attached(
                &chat_spec("codex-die-pw", "prewarm"),
                attachment(Arc::new(RwLock::new(Vec::new()))),
            )
            .expect("prewarm")
        else {
            panic!("ready");
        };
        let dying_dir = dying_session.work_dir().expect("dir");
        pause_ms(120_u64);
        assert_eq!(dying_session.liveness(), CodexWarmLiveness::Exited);
        let dead_res = dying_provider.send_on_warm(
            dying_session,
            &chat_spec("codex-dead-turn", "hi"),
            &ChatHistory::new(Vec::new()),
            &UntrustedText::try_new("hi").expect("msg"),
        );
        let Err(InformationError::Unavailable(_)) = dead_res else {
            panic!("expected unavailable on dead codex session");
        };
        assert!(!dying_dir.exists(), "dead session work dir cleaned");
    }
}
