mod support;
#[cfg(test)]
mod tests {
    use super::support;
    use application::{
        CallResult, DiagnosticEvent, DiagnosticsSink, HttpStatusCode, QuotaCount, RateQuota,
        SecretValue, TransportFailure,
    };
    use broker_toss::{
        ReadRequest, ReadRoute, RequestWait, TossEndpoint, TossHttpClient, TossHttpError,
    };
    use std::sync::{Arc, LazyLock, OnceLock, RwLock};
    use std::time::Duration;

    static EVENTS: LazyLock<RwLock<Vec<(String, CallResult)>>> =
        LazyLock::new(|| RwLock::new(Vec::new()));
    static INSTALLED: OnceLock<()> = OnceLock::new();

    struct Capture;
    impl DiagnosticsSink for Capture {
        fn record(&self, event: &DiagnosticEvent) {
            if let DiagnosticEvent::BrokerCall(call) = event {
                EVENTS
                    .write()
                    .expect("events")
                    .push((call.path.as_str().to_owned(), call.result));
            }
        }
    }

    fn capture() {
        INSTALLED.get_or_init(|| {
            let _installed = broker_toss::install_diagnostics(Arc::new(Capture));
        });
    }

    fn results(path: &str) -> Vec<CallResult> {
        EVENTS
            .read()
            .expect("events")
            .iter()
            .filter(|(seen, _)| seen == path)
            .map(|(_, result)| *result)
            .collect()
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
    }

    fn client(port: u16, time: &Arc<support::FakeTime>) -> TossHttpClient {
        TossHttpClient::new(
            &TossEndpoint::local(port).expect("endpoint"),
            Arc::<support::FakeTime>::clone(time),
            Arc::<support::FakeTime>::clone(time),
        )
        .expect("client")
    }

    fn closed_port() -> u16 {
        let probe = testkit::ConnectionProbe::bind().expect("probe");
        probe.port().expect("port")
    }

    fn holdings() -> ReadRequest {
        ReadRequest::new(ReadRoute::Holdings)
    }

    fn token() -> SecretValue {
        SecretValue::new(b"fake".to_vec())
    }

    #[test]
    fn a_refused_connection_holds_later_reads_without_sending_them() {
        capture();
        let port = closed_port();
        let time = support::time();
        let client = client(port, &time);
        let runtime = runtime();
        for _ in 0_u8..3_u8 {
            assert_eq!(
                runtime
                    .block_on(client.get(&holdings(), &token()))
                    .expect_err("refused"),
                TossHttpError::Transport
            );
        }
        let one_second =
            domain::TimeSpan::try_new(domain::SpanSeconds::new(1), domain::Nanosecond::new(0))
                .expect("span");
        assert_eq!(
            results("/api/v1/holdings"),
            vec![
                CallResult::Transport(TransportFailure::Connect),
                CallResult::Paused(one_second),
            ]
        );
        runtime.block_on(RequestWait::wait(time.as_ref(), Duration::from_secs(1)));
        assert_eq!(
            runtime
                .block_on(client.get(&holdings(), &token()))
                .expect_err("still refused"),
            TossHttpError::Transport
        );
        assert_eq!(
            runtime
                .block_on(client.get(&holdings(), &token()))
                .expect_err("held again"),
            TossHttpError::Transport
        );
        assert_eq!(
            results("/api/v1/holdings"),
            vec![
                CallResult::Transport(TransportFailure::Connect),
                CallResult::Paused(one_second),
                CallResult::Transport(TransportFailure::Connect),
            ]
        );
    }

    #[test]
    fn failed_answers_keep_only_the_numeric_rate_limit_headers() {
        capture();
        let rejected = b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nRetry-After: 2\r\nX-RateLimit-Limit: 5\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: soon\r\nConnection: close\r\n\r\n".to_vec();
        let server = testkit::serve_sequence(vec![
            rejected.clone(),
            rejected.clone(),
            rejected.clone(),
            rejected,
            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nX-RateLimit-Limit: 5\r\nConnection: close\r\n\r\n"
                .to_vec(),
        ])
        .expect("server");
        let time = support::time();
        let client = client(server.port(), &time);
        let runtime = runtime();
        let request = ReadRequest::new(ReadRoute::Accounts);
        let statuses: Vec<u16> = (0_u8..3_u8)
            .map(|_| {
                runtime
                    .block_on(client.get(&request, &token()))
                    .expect("answer")
                    .status()
            })
            .collect();
        assert_eq!(statuses, vec![429, 503, 200]);
        let quota = RateQuota {
            limit: Some(QuotaCount::new(5)),
            remaining: Some(QuotaCount::new(0)),
            reset: None,
            retry_after: Some(QuotaCount::new(2)),
        };
        let limited = CallResult::StatusWithQuota(HttpStatusCode::new(429), quota);
        assert_eq!(
            results("/api/v1/accounts"),
            vec![
                limited,
                limited,
                limited,
                limited,
                CallResult::Status(HttpStatusCode::new(503)),
                CallResult::Status(HttpStatusCode::new(200)),
            ]
        );
        assert_eq!(server.finish().expect("requests").len(), 6);
    }
}
