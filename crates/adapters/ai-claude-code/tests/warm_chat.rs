#[cfg(test)]
mod tests {
    use ai_claude_code::{
        CLAUDE_WARM_MAX_AGE_SECONDS, ClaudeCodeConfig, ClaudeCodeProvider, ClaudeWarmLiveness,
        ClaudeWarmOutcome, HostEnvironment, McpBridgeConfig, RunMcpAttachment, SpawnedPidNotice,
        encode_claude_project_dir_name,
    };
    use application::{
        AiEvent, AiEventStream, AiProvider, AiRunId, AnalysisPrompt, ChatHistory, ChatMessage,
        ChatRole, CollectionQuery, InformationError, IsolationCheck, IsolationFailure,
        ModelSelection, ReasoningEffort, RunInput, RunPurpose, RunSpec, SecretValue,
    };
    use domain::UntrustedText;
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, RwLock};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1_u64);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1_u64, Ordering::Relaxed);
            let dir = PathBuf::from("/tmp").join(format!(
                "sc-claude-warm-{}-{seq}-{label}",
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

    fn make_provider(dir: &Path, script: &Path, projects_dir: &Path) -> ClaudeCodeProvider {
        let work_root = dir.join("work");
        fs::create_dir_all(&work_root).expect("work root");
        fs::create_dir_all(projects_dir).expect("projects dir");
        let tools = BTreeSet::from([String::from("mcp__stock__get_portfolio")]);
        let plugins = BTreeSet::from([String::from("cc-plugin-privacy")]);
        let host_env = HostEnvironment::new_clean(
            dir.to_string_lossy().into_owned(),
            String::from("/usr/bin:/bin"),
            String::from("tester"),
            Some(String::from("tester")),
            dir.to_string_lossy().into_owned(),
        );
        let config = ClaudeCodeConfig::new(
            script.to_path_buf(),
            work_root,
            String::from("stock"),
            tools,
            plugins,
        )
        .expect("config")
        .with_host_environment(host_env)
        .with_cli_projects_dir(projects_dir.to_path_buf())
        .with_preflight_reap_grace_ms(100_u64);
        ClaudeCodeProvider::new(config)
    }

    fn attachment(dir: &Path, pids: Arc<RwLock<Vec<u32>>>) -> RunMcpAttachment {
        let bridge = McpBridgeConfig::try_new(
            String::from("stock"),
            dir.join("mcp-bridge"),
            vec![String::from("--socket"), String::from("/tmp/fake.sock")],
        )
        .expect("bridge");
        RunMcpAttachment::new(bridge, SecretValue::new(b"test-mcp-token-secret".to_vec()))
            .with_spawned_notice(SpawnedPidNotice::new(move |pid| {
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

    fn init_line(mcp_status: &str) -> String {
        format!(
            r#"{{"type":"system","subtype":"init","apiKeySource":"none","permissionMode":"dontAsk","skills":[],"slash_commands":[],"plugins":["cc-plugin-privacy"],"mcp_servers":[{{"name":"stock","status":"{mcp_status}"}}],"tools":["mcp__stock__get_portfolio"],"claude_code_version":"1.2.3","model":"claude-opus-5-5"}}"#
        )
    }

    fn preflight_result_line() -> &'static str {
        r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":""}"#
    }

    fn block_on_test<F: Future<Output = ()>>(future: F) {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt")
            .block_on(future);
    }

    async fn collect_stream(stream: &mut ai_claude_code::ClaudeEventStream) -> (Vec<String>, bool) {
        let mut texts = Vec::new();
        let mut saw_isolation = false;
        while let Some(event) = stream.next().await.expect("next event") {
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

    fn reuse_script_body(spawns_file: &Path, stdin_log: &Path) -> String {
        format!(
            "#!/bin/sh\necho $$ >> \"{}\"\nIFS= read -r first\necho \"$first\" >> \"{}\"\nprintf '%s\\n' '{}'\nprintf '%s\\n' '{}'\nIFS= read -r second\necho \"$second\" >> \"{}\"\nprintf '%s\\n' '{{\"type\":\"stream_event\",\"event\":{{\"type\":\"content_block_delta\",\"delta\":{{\"type\":\"text_delta\",\"text\":\"따뜻한 즉시 응답\"}}}}}}'\nprintf '%s\\n' '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":1,\"result\":\"따뜻한 즉시 응답\"}}'\n",
            spawns_file.display(),
            stdin_log.display(),
            init_line("connected"),
            preflight_result_line(),
            stdin_log.display(),
        )
    }

    async fn prewarm_ready(
        provider: &ClaudeCodeProvider,
        dir: &Path,
        run_id: &str,
        pids: Arc<RwLock<Vec<u32>>>,
    ) -> ai_claude_code::ClaudeWarmSession {
        let outcome = provider
            .prewarm_chat_attached(&chat_spec(run_id, "prewarm"), attachment(dir, pids))
            .await
            .expect("prewarm ok");
        let ClaudeWarmOutcome::Ready(session) = outcome else {
            panic!("expected ready warm session");
        };
        session
    }

    #[test]
    fn claude_prewarm_reuses_same_process_streams_response_and_cleans_workspace_and_projects() {
        const {
            assert!(CLAUDE_WARM_MAX_AGE_SECONDS <= 600_u64);
        }
        block_on_test(async {
            let dir = TempDirGuard::new("reuse");
            let spawns_file = dir.path().join("spawns.log");
            let stdin_log = dir.path().join("stdin.log");
            let projects_dir = dir.path().join("claude-projects");
            let script = write_script(
                dir.path(),
                "fake-claude.sh",
                &reuse_script_body(&spawns_file, &stdin_log),
            );
            let provider = make_provider(dir.path(), &script, &projects_dir);
            let pids = Arc::new(RwLock::new(Vec::new()));
            let session =
                prewarm_ready(&provider, dir.path(), "prewarm-1", Arc::clone(&pids)).await;
            assert_eq!(pids.read().expect("pids").len(), 1_usize);
            assert_eq!(session.liveness().await, ClaudeWarmLiveness::Alive);
            let work_dir = session.work_dir().expect("work dir").to_path_buf();
            assert_eq!(
                fs::metadata(&work_dir).expect("meta").permissions().mode() & 0o777_u32,
                0o700_u32
            );
            let project_trace = projects_dir.join(encode_claude_project_dir_name(&work_dir));
            fs::create_dir_all(&project_trace).expect("project trace");

            let history = ChatHistory::new(vec![ChatMessage::new(
                ChatRole::User,
                UntrustedText::try_new("이전 대화").expect("prev"),
            )]);
            let message = UntrustedText::try_new("지금 잔고 알려줘").expect("msg");
            let mut stream = provider
                .send_on_warm(
                    session,
                    &chat_spec("turn-run-1", "지금 잔고 알려줘"),
                    &history,
                    &message,
                )
                .await
                .expect("send on warm");
            let (texts, saw_isolation) = collect_stream(&mut stream).await;
            assert!(!saw_isolation);
            assert_eq!(texts, vec![String::from("따뜻한 즉시 응답")]);
            assert_eq!(provider.last_cli_version().await.as_deref(), Some("1.2.3"));
            let spawns = fs::read_to_string(&spawns_file).expect("spawns");
            assert_eq!(spawns.lines().count(), 1_usize);
            let stdin_captured = fs::read_to_string(&stdin_log).expect("stdin");
            assert!(stdin_captured.contains("/usage"));
            assert!(stdin_captured.contains("<conversation_history>"));
            assert!(!work_dir.exists());
            assert!(!project_trace.exists());
        });
    }

    #[test]
    fn claude_prewarm_rejects_collection_and_disconnected_mcp_and_cleans_up() {
        block_on_test(async {
            let dir = TempDirGuard::new("reject");
            let projects_dir = dir.path().join("claude-projects");
            let script_body = format!(
                "#!/bin/sh\nIFS= read -r first\nprintf '%s\\n' '{}'\n",
                init_line("failed"),
            );
            let script = write_script(dir.path(), "fake-claude-reject.sh", &script_body);
            let provider = make_provider(dir.path(), &script, &projects_dir);

            let collection_spec = RunSpec::new(
                AiRunId::try_new("col-1").expect("id"),
                RunInput::Collection(CollectionQuery::CodeTopics {
                    instruments: Vec::new(),
                    topics: Vec::new(),
                }),
                ModelSelection::Default,
                ReasoningEffort::Default,
                RunPurpose::WebCollection,
            );
            let col_res = provider
                .prewarm_chat_attached(
                    &collection_spec,
                    attachment(dir.path(), Arc::new(RwLock::new(Vec::new()))),
                )
                .await;
            let Err(InformationError::InvalidResponse(_)) = col_res else {
                panic!("expected invalid response for collection");
            };

            let rejected = provider
                .prewarm_chat_attached(
                    &chat_spec("prewarm-mcp-fail", "prewarm"),
                    attachment(dir.path(), Arc::new(RwLock::new(Vec::new()))),
                )
                .await
                .expect("rejected outcome");
            let ClaudeWarmOutcome::Rejected(IsolationCheck::Rejected(IsolationFailure::McpServers)) =
                rejected
            else {
                panic!("expected McpServers rejection");
            };
            assert_eq!(
                fs::read_dir(dir.path().join("work"))
                    .expect("read work")
                    .count(),
                0_usize
            );
        });
    }

    #[test]
    fn claude_warm_detects_dead_process_and_cleans_dir() {
        block_on_test(async {
            let dir = TempDirGuard::new("dead");
            let projects_dir = dir.path().join("claude-projects");
            let dying_body = format!(
                "#!/bin/sh\nIFS= read -r first\nprintf '%s\\n' '{}'\nprintf '%s\\n' '{}'\nsleep 0.05\nexit 0\n",
                init_line("connected"),
                preflight_result_line(),
            );
            let script = write_script(dir.path(), "dying.sh", &dying_body);
            let provider = make_provider(dir.path(), &script, &projects_dir);
            let ClaudeWarmOutcome::Ready(session) = provider
                .prewarm_chat_attached(
                    &chat_spec("pw-die", "prewarm"),
                    attachment(dir.path(), Arc::new(RwLock::new(Vec::new()))),
                )
                .await
                .expect("prewarm")
            else {
                panic!("expected ready");
            };
            let dying_dir = session.work_dir().expect("work dir").to_path_buf();
            tokio::time::sleep(std::time::Duration::from_millis(120_u64)).await;
            assert_eq!(session.liveness().await, ClaudeWarmLiveness::Exited);
            let send_err = provider
                .send_on_warm(
                    session,
                    &chat_spec("turn-dead", "hi"),
                    &ChatHistory::new(Vec::new()),
                    &UntrustedText::try_new("hi").expect("msg"),
                )
                .await;
            let Err(InformationError::Unavailable(_)) = send_err else {
                panic!("expected unavailable error on dead session");
            };
            assert!(!dying_dir.exists(), "dead session dir cleaned up");
        });
    }

    #[test]
    fn claude_warm_handles_interrupt_and_shutdown_cleanup() {
        block_on_test(async {
            let dir = TempDirGuard::new("life");
            let projects_dir = dir.path().join("claude-projects");
            let interrupt_flag = dir.path().join("got-int");
            let wait_body = format!(
                "#!/bin/sh\ntrap 'touch \"{}\"; exit 0' INT\nIFS= read -r first\nprintf '%s\\n' '{}'\nprintf '%s\\n' '{}'\nIFS= read -r second\nsleep 30\n",
                interrupt_flag.display(),
                init_line("connected"),
                preflight_result_line(),
            );
            let wait_script = write_script(dir.path(), "wait.sh", &wait_body);
            let wait_provider = make_provider(dir.path(), &wait_script, &projects_dir);
            let ClaudeWarmOutcome::Ready(int_session) = wait_provider
                .prewarm_chat_attached(
                    &chat_spec("pw-int", "prewarm"),
                    attachment(dir.path(), Arc::new(RwLock::new(Vec::new()))),
                )
                .await
                .expect("prewarm")
            else {
                panic!("expected ready");
            };
            let turn_run_id = AiRunId::try_new("turn-int-1").expect("id");
            let mut stream = wait_provider
                .send_on_warm(
                    int_session,
                    &chat_spec(turn_run_id.as_str(), "long"),
                    &ChatHistory::new(Vec::new()),
                    &UntrustedText::try_new("long").expect("msg"),
                )
                .await
                .expect("send");
            tokio::time::sleep(std::time::Duration::from_millis(60_u64)).await;
            wait_provider
                .interrupt(&turn_run_id)
                .await
                .expect("interrupt");
            while let Ok(Some(_)) = stream.next().await {}
            assert!(interrupt_flag.exists(), "SIGINT delivered to warm child");

            let ClaudeWarmOutcome::Ready(shutdown_session) = wait_provider
                .prewarm_chat_attached(
                    &chat_spec("pw-shut", "prewarm"),
                    attachment(dir.path(), Arc::new(RwLock::new(Vec::new()))),
                )
                .await
                .expect("prewarm")
            else {
                panic!("expected ready");
            };
            let shutdown_dir = shutdown_session.work_dir().expect("dir").to_path_buf();
            let project_trace = projects_dir.join(encode_claude_project_dir_name(&shutdown_dir));
            fs::create_dir_all(&project_trace).expect("trace");
            shutdown_session.shutdown().await;
            assert!(!shutdown_dir.exists(), "shutdown removes 0700 work dir");
            assert!(!project_trace.exists(), "shutdown removes project trace");
        });
    }
}
