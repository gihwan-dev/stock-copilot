#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{
        AiRunId, ExecutablePath, PeerProcessInfo, PeerProcessInspector, PeerProcessLookupError,
        ProcessId, RecordOutcome, RunKind, SystemPortError, ToolCallLedger, ToolCallRecord,
        ToolName,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use mcp_server::{
        McpServerConfig, McpServerError, McpServerHandle, McpTool, PeerInspectorMode,
        PeerProcessTarget, RunIdentity, RunServerDeps, RunServerRequest, RunSocketSpec,
        ToolAccessKind, ToolErrorPayload, ToolFuture, ToolInvocation, ToolLedgerMode, ToolRegistry,
        ToolSpec, build_object_schema,
    };
    use serde_json::{Map, Value, json};
    use testkit_ports::SteppedClock;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            use std::os::unix::fs::PermissionsExt;
            let mut raw = [0_u8; 4];
            getrandom::fill(&mut raw).expect("temp dir entropy");
            let hex = format!("{:08x}", u32::from_be_bytes(raw));
            let root = testkit::canonical_temp_dir().expect("canonical tmp");
            let dir = root.join(format!("wr-{label}-{hex}"));
            std::fs::create_dir_all(&dir).expect("temp base");
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700_u32))
                .expect("chmod");
            Self(dir)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _removed = std::fs::remove_dir_all(&self.0);
        }
    }

    fn timestamp_at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(0_i32),
        )
        .expect("valid timestamp")
    }

    struct StubInspector {
        parent_pid: ProcessId,
        executable: ExecutablePath,
    }

    impl PeerProcessInspector for StubInspector {
        fn inspect(
            &self,
            _pid: ProcessId,
        ) -> impl Future<Output = Result<PeerProcessInfo, PeerProcessLookupError>> + Send {
            std::future::ready(Ok(PeerProcessInfo::new(
                self.parent_pid,
                self.executable.clone(),
            )))
        }
    }

    #[derive(Default)]
    struct RecordingLedger {
        records: RwLock<Vec<ToolCallRecord>>,
    }

    impl RecordingLedger {
        fn snapshot(&self) -> Vec<ToolCallRecord> {
            self.records.read().expect("ledger read").clone()
        }
    }

    impl ToolCallLedger for RecordingLedger {
        fn record_call(
            &self,
            record: &ToolCallRecord,
        ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
            self.records
                .write()
                .expect("ledger write")
                .push(record.clone());
            std::future::ready(Ok(RecordOutcome::Recorded))
        }
    }

    struct EchoRunTool {
        seen_runs: Arc<RwLock<Vec<AiRunId>>>,
    }

    impl McpTool for EchoRunTool {
        fn spec(&self) -> ToolSpec {
            ToolSpec::try_new(
                ToolName::try_new("echo_run").expect("tool name"),
                "echo active run id",
                ToolAccessKind::ReadOnly,
                build_object_schema(Map::new(), &[]),
                None,
            )
            .expect("tool spec")
        }

        fn invoke<'a>(&'a self, invocation: ToolInvocation<'a>) -> ToolFuture<'a> {
            let run_id = invocation.run_id.clone();
            self.seen_runs
                .write()
                .expect("seen runs")
                .push(run_id.clone());
            Box::pin(async move {
                Ok::<Value, ToolErrorPayload>(json!({
                    "run_id": run_id.as_str(),
                    "cash_krw": "1234567"
                }))
            })
        }
    }

    async fn read_json(reader: &mut BufReader<tokio::net::unix::OwnedReadHalf>) -> Value {
        let mut line = String::new();
        let count = tokio::time::timeout(Duration::from_secs(2_u64), reader.read_line(&mut line))
            .await
            .expect("read timeout")
            .expect("read line");
        assert!(count > 0_usize, "non-empty json line");
        serde_json::from_str(&line).expect("valid json")
    }

    async fn write_json(writer: &mut tokio::net::unix::OwnedWriteHalf, value: &Value) {
        let encoded = format!("{}\n", serde_json::to_string(value).expect("encode"));
        writer.write_all(encoded.as_bytes()).await.expect("write");
        writer.flush().await.expect("flush");
    }

    async fn connect_and_init(
        socket_path: &std::path::Path,
        token: &[u8],
    ) -> (
        BufReader<tokio::net::unix::OwnedReadHalf>,
        tokio::net::unix::OwnedWriteHalf,
    ) {
        let stream = UnixStream::connect(socket_path).await.expect("connect");
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        let mut auth_line = b"AUTH ".to_vec();
        auth_line.extend_from_slice(token);
        auth_line.push(b'\n');
        write_half.write_all(&auth_line).await.expect("write auth");
        write_half.flush().await.expect("flush auth");
        write_json(
            &mut write_half,
            &json!({
                "jsonrpc": "2.0",
                "id": 1_i32,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": {"name": "test-client", "version": "1.0"}
                }
            }),
        )
        .await;
        let _init = read_json(&mut reader).await;
        write_json(
            &mut write_half,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        )
        .await;
        (reader, write_half)
    }

    fn start_rebind_server(
        base: &std::path::Path,
        clock: Arc<SteppedClock>,
        initial_run: AiRunId,
        seen_runs: Arc<RwLock<Vec<AiRunId>>>,
        ledger: Arc<RecordingLedger>,
    ) -> McpServerHandle<SteppedClock> {
        let parent = ProcessId::try_new(42_424_u32).expect("parent pid");
        let bridge = ExecutablePath::try_new("/usr/local/bin/mcp-bridge").expect("bridge");
        let mut registry = ToolRegistry::new();
        registry
            .register(Arc::new(EchoRunTool { seen_runs }))
            .expect("register tool");
        let deps = RunServerDeps::new(
            clock,
            PeerInspectorMode::Configured(Arc::new(StubInspector {
                parent_pid: parent,
                executable: bridge.clone(),
            })),
            McpServerConfig::default_config().expect("default config"),
        )
        .with_tools(Arc::new(registry), ToolLedgerMode::Configured(ledger));
        McpServerHandle::start(RunServerRequest::new(
            RunIdentity::new(initial_run, RunKind::Analysis),
            RunSocketSpec::generate_under(base).expect("socket spec"),
            PeerProcessTarget::with_parent(parent, bridge),
            deps,
        ))
        .expect("start server")
    }

    #[test]
    fn bind_active_run_id_rebinds_once_and_preserves_auth_and_re_routes_tool_ledger() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let base = TempDirGuard::new("rb");
            let clock = Arc::new(SteppedClock::new(timestamp_at(1_700_000_000_i64)));
            let initial_run = AiRunId::try_new("warm-prewarm-1").expect("initial id");
            let turn_run = AiRunId::try_new("chat-turn-42").expect("turn id");
            let third_run = AiRunId::try_new("chat-turn-99").expect("third id");
            let seen_runs = Arc::new(RwLock::new(Vec::new()));
            let ledger = Arc::new(RecordingLedger::default());
            let handle = start_rebind_server(
                base.path(),
                clock,
                initial_run.clone(),
                Arc::clone(&seen_runs),
                Arc::clone(&ledger),
            );
            let token_before = handle.token().as_exposed_bytes().to_vec();
            let (mut reader, mut write_half) =
                connect_and_init(handle.socket_path(), &token_before).await;

            assert_eq!(handle.bind_active_run_id(turn_run.clone()), Ok(()));
            assert_eq!(handle.run_id(), &initial_run);
            assert_eq!(handle.active_run_id(), &turn_run);
            assert_eq!(handle.run_kind(), RunKind::Analysis);
            assert_eq!(handle.token().as_exposed_bytes(), token_before.as_slice());
            assert_eq!(
                handle.bind_active_run_id(third_run),
                Err(McpServerError::ActiveRunIdAlreadyBound)
            );

            write_json(
                &mut write_half,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 2_i32,
                    "method": "tools/call",
                    "params": {"name": "echo_run", "arguments": {}}
                }),
            )
            .await;
            let reply = read_json(&mut reader).await;
            assert!(reply.to_string().contains(turn_run.as_str()));
            assert_eq!(
                seen_runs.read().expect("seen").as_slice(),
                std::slice::from_ref(&turn_run)
            );
            let recorded = ledger.snapshot();
            assert_eq!(recorded.len(), 1_usize);
            assert_eq!(
                recorded.first().map(ToolCallRecord::run_id),
                Some(&turn_run)
            );

            {
                let _closed_write = write_half;
                let _closed_reader = reader;
            }
            let _events = handle.shutdown().await;
        });
    }

    #[test]
    fn bind_active_run_id_rejects_revoked_and_expired_sessions() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let base = TempDirGuard::new("in");
            let clock = Arc::new(SteppedClock::new(timestamp_at(1_700_000_000_i64)));
            let initial_run = AiRunId::try_new("warm-revoked-1").expect("initial");
            let next_run = AiRunId::try_new("turn-after-revoke").expect("next");
            let bridge = ExecutablePath::try_new("/usr/local/bin/mcp-bridge").expect("bridge");

            let revoked_handle = McpServerHandle::start(RunServerRequest::new(
                RunIdentity::new(initial_run.clone(), RunKind::Analysis),
                RunSocketSpec::generate_under(base.path()).expect("socket"),
                PeerProcessTarget::pending_parent(bridge.clone()),
                RunServerDeps::new(
                    Arc::clone(&clock),
                    PeerInspectorMode::<StubInspector>::Unconfigured,
                    McpServerConfig::default_config().expect("cfg"),
                ),
            ))
            .expect("start revoked");
            revoked_handle.revoke_token();
            assert_eq!(
                revoked_handle.bind_active_run_id(next_run.clone()),
                Err(McpServerError::RunSessionInactive)
            );
            assert_eq!(revoked_handle.active_run_id(), &initial_run);
            let _revoked_events = revoked_handle.shutdown().await;

            let expired_handle = McpServerHandle::start(RunServerRequest::new(
                RunIdentity::new(initial_run.clone(), RunKind::Analysis),
                RunSocketSpec::generate_under(base.path()).expect("socket"),
                PeerProcessTarget::pending_parent(bridge),
                RunServerDeps::new(
                    Arc::clone(&clock),
                    PeerInspectorMode::<StubInspector>::Unconfigured,
                    McpServerConfig::default_config().expect("cfg"),
                ),
            ))
            .expect("start expired");
            clock
                .advance_to(timestamp_at(1_700_002_000_i64))
                .expect("advance");
            assert_eq!(
                expired_handle.bind_active_run_id(next_run),
                Err(McpServerError::RunSessionInactive)
            );
            assert_eq!(expired_handle.active_run_id(), &initial_run);
            let _expired_events = expired_handle.shutdown().await;
        });
    }
}
