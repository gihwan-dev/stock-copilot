#[cfg(test)]
mod tests {
    use std::fs::{self, DirBuilder};
    use std::io::Write;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use application::{
        AiRunId, ExecutablePath, PeerProcessInfo, PeerProcessInspector, PeerProcessLookupError,
        ProcessId, RunKind,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use mcp_server::{
        AuthLineLimit, ConnectionEvent, ConnectionRejection, MaxConcurrentConnections,
        McpServerConfig, McpServerHandle, PeerInspectorMode, PeerProcessTarget,
        PeerVerificationFailure, RunIdentity, RunServerDeps, RunServerRequest, RunSocketSpec,
        TokenTtl,
    };
    use testkit_ports::SteppedClock;
    use tokio::io::AsyncReadExt;
    use tokio::net::UnixStream;

    const UNREAD_REQUEST: &[u8] = br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}
"#;
    const OVER_CAP_CONNECTIONS: usize = 24_usize;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("테스트 런타임")
    }

    fn ignore_io_result(result: std::io::Result<()>) {
        match result {
            Ok(()) => {}
            Err(_error) => {}
        }
    }

    struct TempBaseDir {
        path: PathBuf,
    }

    impl TempBaseDir {
        fn new(tag: &str) -> Self {
            let mut raw = [0_u8; 4];
            getrandom::fill(&mut raw).expect("임시 폴더 난수");
            let hex = format!("{:08x}", u32::from_be_bytes(raw));
            let canonical_tmp = testkit::canonical_temp_dir().expect("임시 루트 정규화");
            let path = canonical_tmp.join(format!("m01-{tag}-{hex}"));
            DirBuilder::new()
                .mode(0o700_u32)
                .create(&path)
                .expect("테스트 기본 폴더 생성");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempBaseDir {
        fn drop(&mut self) {
            if self.path.exists() {
                ignore_io_result(fs::remove_dir_all(&self.path));
            }
        }
    }

    struct HangingPeerInspector;

    impl PeerProcessInspector for HangingPeerInspector {
        async fn inspect(&self, _: ProcessId) -> Result<PeerProcessInfo, PeerProcessLookupError> {
            tokio::time::sleep(Duration::from_secs(30_u64)).await;
            Err(PeerProcessLookupError::Unavailable)
        }
    }

    fn timestamp_at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(0_i32),
        )
        .expect("유효한 시각")
    }

    fn start_single_slot_server(base: &TempBaseDir, run_id: &str) -> McpServerHandle<SteppedClock> {
        let clock = Arc::new(SteppedClock::new(timestamp_at(1_700_000_000_i64)));
        let cfg = McpServerConfig::try_new(
            AuthLineLimit::default_limit(),
            Duration::from_secs(1_u64),
            Duration::from_millis(80_u64),
            MaxConcurrentConnections::try_new(1_usize).expect("동시 1연결"),
            TokenTtl::default_ttl().expect("기본 TTL"),
        )
        .expect("타임아웃 설정");
        let deps = RunServerDeps::new(
            clock,
            PeerInspectorMode::Configured(Arc::new(HangingPeerInspector)),
            cfg,
        );
        let parent = ProcessId::try_new(7777_u32).expect("부모 PID");
        let exe =
            ExecutablePath::try_new("/Applications/StockCopilot.app/Contents/MacOS/mcp-bridge")
                .expect("실행 경로");
        McpServerHandle::start(RunServerRequest::new(
            RunIdentity::new(AiRunId::try_new(run_id).expect("run id"), RunKind::Analysis),
            RunSocketSpec::generate_under(base.path()).expect("소켓"),
            PeerProcessTarget::with_parent(parent, exe),
            deps,
        ))
        .expect("서버 시작")
    }

    fn connect_and_queue_request(socket_path: &Path) -> UnixStream {
        let mut client =
            std::os::unix::net::UnixStream::connect(socket_path).expect("상한 초과 연결");
        client
            .write_all(UNREAD_REQUEST)
            .expect("서버가 읽지 않을 요청을 큐에 넣는다");
        client.set_nonblocking(true).expect("비차단 전환");
        UnixStream::from_std(client).expect("tokio 소켓 전환")
    }

    async fn expect_clean_eof(client: &mut UnixStream, context: &str) {
        let mut buffer = [0_u8; 256];
        let Ok(read) =
            tokio::time::timeout(Duration::from_secs(3_u64), client.read(&mut buffer)).await
        else {
            panic!("{context}: EOF 대기 시간 초과");
        };
        match read {
            Ok(count) => assert_eq!(count, 0_usize, "{context}: 응답 없이 EOF로 닫혀야 한다"),
            Err(error) => panic!("{context}: 연결 재설정 없이 닫혀야 한다: {error}"),
        }
    }

    fn count_accepted(events: &[ConnectionEvent]) -> usize {
        events
            .iter()
            .filter(|event| match event {
                ConnectionEvent::Accepted { .. } => true,
                ConnectionEvent::Rejected { .. }
                | ConnectionEvent::Closed { .. }
                | ConnectionEvent::AcceptFailed { .. }
                | ConnectionEvent::SessionTaskFailed { .. } => false,
            })
            .count()
    }

    fn count_rejections(events: &[ConnectionEvent], expected: ConnectionRejection) -> usize {
        events
            .iter()
            .filter(|event| match event {
                ConnectionEvent::Rejected { reason, .. } => *reason == expected,
                ConnectionEvent::Accepted { .. }
                | ConnectionEvent::Closed { .. }
                | ConnectionEvent::AcceptFailed { .. }
                | ConnectionEvent::SessionTaskFailed { .. } => false,
            })
            .count()
    }

    async fn wait_for_rejection_count(
        handle: &McpServerHandle<SteppedClock>,
        expected: ConnectionRejection,
        count: usize,
    ) -> Vec<ConnectionEvent> {
        for _attempt in 0_usize..300_usize {
            let events = handle.events();
            if count_rejections(&events, expected) >= count {
                return events;
            }
            tokio::time::sleep(Duration::from_millis(10_u64)).await;
        }
        handle.events()
    }

    #[test]
    fn over_cap_connections_with_unread_input_close_with_eof() {
        runtime().block_on(async {
            let base = TempBaseDir::new("cap-eof");
            let server = start_single_slot_server(&base, "run-cap-eof");
            let holder = UnixStream::connect(server.socket_path())
                .await
                .expect("슬롯을 쥐는 첫 연결");
            tokio::time::sleep(Duration::from_millis(20_u64)).await;

            let mut rejected: Vec<UnixStream> = (0_usize..OVER_CAP_CONNECTIONS)
                .map(|_index| connect_and_queue_request(server.socket_path()))
                .collect();
            for (index, client) in rejected.iter_mut().enumerate() {
                expect_clean_eof(client, &format!("상한 초과 연결 {index}")).await;
            }

            let events = wait_for_rejection_count(
                &server,
                ConnectionRejection::ConnectionLimitReached,
                OVER_CAP_CONNECTIONS,
            )
            .await;
            assert_eq!(
                count_rejections(&events, ConnectionRejection::ConnectionLimitReached),
                OVER_CAP_CONNECTIONS,
                "상한 초과 연결은 모두 거부로 기록된다"
            );
            assert_eq!(
                count_accepted(&events),
                0_usize,
                "거부된 연결의 입력은 처리되지 않는다"
            );
            let _holder = holder;
            tokio::time::timeout(Duration::from_secs(2_u64), server.shutdown())
                .await
                .expect("종료가 비우기에 묶이지 않는다");
        });
    }

    #[test]
    fn slot_is_free_once_client_sees_eof_while_old_socket_stays_open() {
        runtime().block_on(async {
            let base = TempBaseDir::new("slot-eof");
            let server = start_single_slot_server(&base, "run-slot-eof");
            let mut first = connect_and_queue_request(server.socket_path());
            expect_clean_eof(&mut first, "조회 시간 초과 연결").await;

            let mut second = connect_and_queue_request(server.socket_path());
            expect_clean_eof(&mut second, "EOF 직후 다시 연결").await;

            let events = wait_for_rejection_count(
                &server,
                ConnectionRejection::Peer(PeerVerificationFailure::InspectionTimedOut),
                2_usize,
            )
            .await;
            assert_eq!(
                count_rejections(&events, ConnectionRejection::ConnectionLimitReached),
                0_usize,
                "EOF를 본 시점에는 슬롯이 이미 비어 있다"
            );
            assert_eq!(
                count_rejections(
                    &events,
                    ConnectionRejection::Peer(PeerVerificationFailure::InspectionTimedOut),
                ),
                2_usize,
                "두 연결 모두 슬롯을 얻어 조회 단계까지 간다"
            );
            let _first = first;
            tokio::time::timeout(Duration::from_secs(2_u64), server.shutdown())
                .await
                .expect("종료가 비우기에 묶이지 않는다");
        });
    }
}
