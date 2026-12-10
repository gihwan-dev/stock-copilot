#[cfg(test)]
mod tests {
    use ai_codex::{
        CODEX_WARM_MAX_AGE_SECONDS, CodexActivation, CodexAnalysisProfile, CodexApiKeyEnv,
        CodexHostEnvironment, CodexMcpAttachment, CodexPreflightCancel, CodexProvider,
        CodexProviderConfig, CodexSpawnedPidNotice, CodexWarmLiveness, CodexWarmOutcome,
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

    fn assert_codex_stdin_with_history(stdin_log: &Path) {
        let stdin_captured = fs::read_to_string(stdin_log).expect("stdin");
        assert!(
            stdin_captured.contains("\"method\":\"initialize\""),
            "initialize sent"
        );
        assert!(
            stdin_captured.contains("\"method\":\"thread/start\""),
            "thread/start sent"
        );
        assert!(
            stdin_captured.contains("\"method\":\"mcpServerStatus/list\""),
            "mcpServerStatus/list sent"
        );
        assert!(
            stdin_captured.contains("\"method\":\"turn/start\""),
            "turn/start sent"
        );
        assert!(
            stdin_captured.contains("<conversation_history>"),
            "history wrapper present"
        );
        assert!(stdin_captured.contains("이전 답변"), "prior turn sent");
        assert!(
            stdin_captured.contains("오늘 시장 어때"),
            "user message sent"
        );
    }

    #[test]
    fn codex_prewarm_reuses_app_server_handles_initialize_and_cleans_work_dir() {
        const {
            assert!(CODEX_WARM_MAX_AGE_SECONDS <= 300_u64);
        }
        let dir = TempDirGuard::new("reuse");
        let spawns_file = dir.path().join("spawns.log");
        let stdin_log = dir.path().join("stdin.log");
        let script = write_script(
            dir.path(),
            "fake-codex.sh",
            &reuse_script_body(&spawns_file, &stdin_log),
        );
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
        assert_codex_stdin_with_history(&stdin_log);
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
        let release_marker = dir.path().join("release-exit");
        let dying_body = format!(
            "#!/bin/sh\nIFS= read -r l1\nprintf '%s\\n' '{}'\nIFS= read -r l2\nIFS= read -r l3\nprintf '%s\\n' '{}'\nIFS= read -r l4\nprintf '%s\\n' '{}'\nwhile [ ! -e '{}' ]; do sleep 0.01; done\nexit 0\n",
            init_result_line(),
            thread_start_result_line(),
            mcp_status_line("connected"),
            release_marker.display(),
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
        assert_eq!(dying_session.liveness(), CodexWarmLiveness::Alive);
        fs::write(&release_marker, b"").expect("release marker");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10_u64);
        while dying_session.liveness() == CodexWarmLiveness::Alive
            && std::time::Instant::now() < deadline
        {
            pause_ms(10_u64);
        }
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

    fn pid_is_alive_or_zombie(pid: u32) -> bool {
        std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    fn make_provider_with_security(
        dir: &Path,
        script: &Path,
        activation: CodexActivation,
        api_key: CodexApiKeyEnv,
    ) -> CodexProvider {
        let work_root = dir.join("work");
        fs::create_dir_all(&work_root).expect("work root");
        let env = CodexHostEnvironment::new(
            dir.to_string_lossy().into_owned(),
            String::from("/usr/bin:/bin"),
            String::from("tester"),
            api_key,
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
        .with_activation(activation)
        .with_initialize_handshake();
        CodexProvider::new(config)
    }

    #[test]
    fn codex_prewarm_rejects_locked_until_s09_alone_and_api_key_present_alone() {
        let dir = TempDirGuard::new("sec-gate");
        let spawn_marker = dir.path().join("spawned");
        let script = write_script(
            dir.path(),
            "should-not-run.sh",
            &format!("#!/bin/sh\ntouch \"{}\"\n", spawn_marker.display()),
        );

        let locked_provider = make_provider_with_security(
            dir.path(),
            &script,
            CodexActivation::LockedUntilS09,
            CodexApiKeyEnv::Absent,
        );
        let locked_res = locked_provider.prewarm_chat_attached(
            &chat_spec("codex-locked", "prewarm"),
            attachment(Arc::new(RwLock::new(Vec::new()))),
        );
        let Err(InformationError::Unavailable(_)) = locked_res else {
            panic!("expected Unavailable when LockedUntilS09 alone");
        };
        assert!(!spawn_marker.exists(), "locked gate must not spawn CLI");

        let api_key_provider = make_provider_with_security(
            dir.path(),
            &script,
            CodexActivation::S09Passed,
            CodexApiKeyEnv::Present,
        );
        let api_key_res = api_key_provider.prewarm_chat_attached(
            &chat_spec("codex-apikey", "prewarm"),
            attachment(Arc::new(RwLock::new(Vec::new()))),
        );
        let Err(InformationError::Unavailable(_)) = api_key_res else {
            panic!("expected Unavailable when ApiKeyPresent alone");
        };
        assert!(!spawn_marker.exists(), "api key gate must not spawn CLI");
    }

    #[test]
    fn codex_warm_explicit_shutdown_sends_sigterm_and_drop_kills_without_sigterm() {
        let dir = TempDirGuard::new("sigterm-drop");
        let term_marker = dir.path().join("got-term");
        let wait_body = format!(
            "#!/bin/sh\ntrap 'touch \"{}\"; exit 0' TERM\nIFS= read -r l1\nprintf '%s\\n' '{}'\nIFS= read -r l2\nIFS= read -r l3\nprintf '%s\\n' '{}'\nIFS= read -r l4\nprintf '%s\\n' '{}'\nsleep 30 &\nwait $!\n",
            term_marker.display(),
            init_result_line(),
            thread_start_result_line(),
            mcp_status_line("connected"),
        );
        let script = write_script(dir.path(), "term-codex.sh", &wait_body);
        let provider = make_provider(dir.path(), &script);

        let shut_pids = Arc::new(RwLock::new(Vec::new()));
        let CodexWarmOutcome::Ready(shut_session) = provider
            .prewarm_chat_attached(
                &chat_spec("codex-term-pw", "prewarm"),
                attachment(Arc::clone(&shut_pids)),
            )
            .expect("prewarm")
        else {
            panic!("ready");
        };
        let shut_pid = *shut_pids.read().expect("pids").first().expect("pid");
        let shut_dir = shut_session.work_dir().expect("dir");
        shut_session.shutdown();
        assert!(term_marker.exists(), "explicit shutdown must send SIGTERM");
        assert!(!shut_dir.exists(), "shutdown removes work dir");
        assert!(
            !pid_is_alive_or_zombie(shut_pid),
            "shutdown reaps codex child"
        );

        let _removed = fs::remove_file(&term_marker);
        let drop_pids = Arc::new(RwLock::new(Vec::new()));
        let CodexWarmOutcome::Ready(drop_session) = provider
            .prewarm_chat_attached(
                &chat_spec("codex-drop-pw", "prewarm"),
                attachment(Arc::clone(&drop_pids)),
            )
            .expect("prewarm")
        else {
            panic!("ready");
        };
        let drop_pid = *drop_pids.read().expect("pids").first().expect("pid");
        let drop_dir = drop_session.work_dir().expect("dir");
        {
            let _dropped = drop_session;
        }
        assert!(!term_marker.exists(), "drop uses SIGKILL not SIGTERM");
        assert!(!drop_dir.exists(), "drop removes work dir");
        assert!(
            !pid_is_alive_or_zombie(drop_pid),
            "drop reaps codex child without zombie"
        );
    }

    #[test]
    fn codex_send_on_warm_empty_history_sends_direct_prompt_without_history_tag() {
        let dir = TempDirGuard::new("empty-hist");
        let spawns_file = dir.path().join("spawns.log");
        let stdin_log = dir.path().join("stdin.log");
        let script = write_script(
            dir.path(),
            "fake-codex-empty.sh",
            &reuse_script_body(&spawns_file, &stdin_log),
        );
        let provider = make_provider(dir.path(), &script);
        let CodexWarmOutcome::Ready(session) = provider
            .prewarm_chat_attached(
                &chat_spec("codex-empty-pw", "prewarm"),
                attachment(Arc::new(RwLock::new(Vec::new()))),
            )
            .expect("prewarm")
        else {
            panic!("ready");
        };
        let prompt = "코덱스 빈 이력 질문";
        let mut stream = provider
            .send_on_warm(
                session,
                &chat_spec("codex-empty-turn", prompt),
                &ChatHistory::new(Vec::new()),
                &UntrustedText::try_new(prompt).expect("msg"),
            )
            .expect("send on warm");
        let (texts, _iso) = collect_warm_stream(&mut stream);
        assert_eq!(texts, vec![String::from("코덱스 예열 응답")]);
        let stdin_captured = fs::read_to_string(&stdin_log).expect("stdin");
        assert!(
            stdin_captured.contains(prompt),
            "empty history sends direct spec prompt"
        );
        assert!(
            !stdin_captured.contains("<conversation_history>"),
            "empty history omits conversation_history tag"
        );
    }

    fn make_timed_provider(
        dir: &Path,
        script: &Path,
        work_root: &Path,
        timeout: std::time::Duration,
    ) -> CodexProvider {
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
        CodexProvider::new(
            CodexProviderConfig::new(
                script.to_path_buf(),
                work_root.to_path_buf(),
                env,
                profile,
                ModelName::try_new("gpt-6.1-sol").expect("model"),
            )
            .with_activation(CodexActivation::S09Passed)
            .with_initialize_handshake()
            .with_preflight_timeout(timeout),
        )
    }

    #[test]
    fn codex_prewarm_enforces_finite_timeout_on_hung_cli() {
        let dir = TempDirGuard::new("hang-timeout");
        let hang_script = write_script(
            dir.path(),
            "hang-codex.sh",
            "#!/bin/sh\nIFS= read -r l1\nsleep 30\n",
        );
        let work_root = dir.path().join("work");
        fs::create_dir_all(&work_root).expect("work root");
        let timeout_provider = Arc::new(make_timed_provider(
            dir.path(),
            &hang_script,
            &work_root,
            std::time::Duration::from_millis(120_u64),
        ));
        let timeout_pids = Arc::new(RwLock::new(Vec::new()));
        let (timeout_tx, timeout_rx) = std::sync::mpsc::channel();
        let timeout_worker = {
            let provider_ref = Arc::clone(&timeout_provider);
            let pids_ref = Arc::clone(&timeout_pids);
            std::thread::spawn(move || {
                let result = provider_ref.prewarm_chat_attached(
                    &chat_spec("codex-timeout", "prewarm"),
                    attachment(pids_ref),
                );
                let _sent = timeout_tx.send(result);
            })
        };
        let timeout_res = timeout_rx
            .recv_timeout(std::time::Duration::from_secs(3_u64))
            .expect("codex preflight timeout must return promptly");
        timeout_worker.join().expect("timeout worker join");
        let Err(InformationError::Unavailable(_)) = timeout_res else {
            panic!("expected Unavailable on codex preflight timeout");
        };
        let timed_out_pid = timeout_pids.read().expect("pids").first().copied();
        if let Some(pid) = timed_out_pid {
            assert!(!pid_is_alive_or_zombie(pid), "timed out codex child reaped");
        }
    }

    #[test]
    fn codex_prewarm_unblocks_on_external_cancel_for_hung_cli() {
        let dir = TempDirGuard::new("hang-cancel");
        let hang_script = write_script(
            dir.path(),
            "hang-codex.sh",
            "#!/bin/sh\nIFS= read -r l1\nsleep 30\n",
        );
        let work_root = dir.path().join("work");
        fs::create_dir_all(&work_root).expect("work root");
        let cancel_provider = Arc::new(make_timed_provider(
            dir.path(),
            &hang_script,
            &work_root,
            std::time::Duration::from_secs(20_u64),
        ));
        let cancel = CodexPreflightCancel::new();
        let cancel_trigger = cancel.clone();
        let cancel_pids = Arc::new(RwLock::new(Vec::new()));
        let (cancel_tx, cancel_rx) = std::sync::mpsc::channel();
        let worker = {
            let provider_ref = Arc::clone(&cancel_provider);
            let pids_ref = Arc::clone(&cancel_pids);
            std::thread::spawn(move || {
                let result = provider_ref.prewarm_chat_attached_with_cancel(
                    &chat_spec("codex-cancel", "prewarm"),
                    attachment(pids_ref),
                    &cancel,
                );
                let _sent = cancel_tx.send(result);
            })
        };
        pause_ms(60_u64);
        cancel_trigger.cancel();
        let cancel_res = cancel_rx
            .recv_timeout(std::time::Duration::from_secs(3_u64))
            .expect("codex cancel must unblock immediately");
        worker.join().expect("join");
        let Err(InformationError::Unavailable(_)) = cancel_res else {
            panic!("expected Unavailable on codex external cancel");
        };
        let cancelled_pid = cancel_pids.read().expect("pids").first().copied();
        if let Some(pid) = cancelled_pid {
            assert!(!pid_is_alive_or_zombie(pid), "cancelled codex child reaped");
        }
        assert_eq!(
            fs::read_dir(&work_root).expect("work").count(),
            0_usize,
            "cancelled codex preflight cleans work root"
        );
    }
}
