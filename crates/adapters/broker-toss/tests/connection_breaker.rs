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

    use application::CallMethod;
    use broker_toss::PublicDocsRoute;
    use std::future::Future;
    use std::pin::Pin;
    use tokio::sync::Semaphore;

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
                    .push((routed(call.method, call.path.as_str()), call.result));
            }
        }
    }

    fn routed(method: CallMethod, path: &str) -> String {
        match method {
            CallMethod::Get => path.to_owned(),
            CallMethod::Post => format!("POST {path}"),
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

    struct GatedWait {
        time: Arc<support::FakeTime>,
        entered: Arc<Semaphore>,
        gate: Arc<Semaphore>,
    }

    impl RequestWait for GatedWait {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(async move {
                self.entered.add_permits(1);
                self.gate.acquire().await.expect("gate").forget();
                RequestWait::wait(self.time.as_ref(), duration).await;
            })
        }
    }

    fn one_second() -> domain::TimeSpan {
        domain::TimeSpan::try_new(domain::SpanSeconds::new(1), domain::Nanosecond::new(0))
            .expect("span")
    }

    #[test]
    fn a_read_that_waited_for_its_turn_is_not_sent_once_a_hold_has_opened() {
        capture();
        let port = closed_port();
        let time = support::time();
        let entered = Arc::new(Semaphore::new(0));
        let gate = Arc::new(Semaphore::new(0));
        let wait = Arc::new(GatedWait {
            time: Arc::clone(&time),
            entered: Arc::clone(&entered),
            gate: Arc::clone(&gate),
        });
        let client = Arc::new(
            TossHttpClient::new(
                &TossEndpoint::local(port).expect("endpoint"),
                Arc::<support::FakeTime>::clone(&time),
                wait,
            )
            .expect("client"),
        );
        let runtime = runtime();
        let master = ReadRequest::new(ReadRoute::Instruments);
        assert_eq!(
            runtime
                .block_on(client.get(&master, &token()))
                .expect_err("refused"),
            TossHttpError::Transport
        );
        runtime.block_on(RequestWait::wait(time.as_ref(), Duration::from_secs(1)));
        let waiting = Arc::clone(&client);
        let queued = runtime.spawn(async move {
            waiting
                .get(&ReadRequest::new(ReadRoute::Instruments), &token())
                .await
        });
        let outcome = runtime.block_on(async {
            entered.acquire().await.expect("entered").forget();
            let probe = client
                .get(&ReadRequest::new(ReadRoute::FxRate), &token())
                .await;
            gate.add_permits(1);
            (probe, queued.await.expect("queued"))
        });
        let (probe, held) = outcome;
        assert_eq!(probe.expect_err("probe"), TossHttpError::Transport);
        assert_eq!(held.expect_err("held"), TossHttpError::Transport);
        assert_eq!(
            results("/api/v1/stocks/all"),
            vec![
                CallResult::Transport(TransportFailure::Connect),
                CallResult::Paused(one_second()),
            ]
        );
        assert_eq!(
            results("/api/v1/exchange-rate"),
            vec![CallResult::Transport(TransportFailure::Connect)]
        );
    }

    #[test]
    fn token_issue_and_public_docs_are_still_sent_during_a_hold() {
        capture();
        let port = closed_port();
        let time = support::time();
        let client = client(port, &time);
        let runtime = runtime();
        let orders = ReadRequest::new(ReadRoute::Orders);
        for _ in 0_u8..2_u8 {
            assert_eq!(
                runtime
                    .block_on(client.get(&orders, &token()))
                    .expect_err("held"),
                TossHttpError::Transport
            );
        }
        let secret = SecretValue::new(b"fake-id".to_vec());
        assert_eq!(
            runtime
                .block_on(broker_toss::issue_token(&client, &secret, &secret))
                .expect_err("sent"),
            TossHttpError::Transport
        );
        assert_eq!(
            runtime
                .block_on(client.get_public_doc(PublicDocsRoute::Versions))
                .expect_err("sent"),
            TossHttpError::Transport
        );
        assert_eq!(
            runtime
                .block_on(client.get(&orders, &token()))
                .expect_err("still held"),
            TossHttpError::Transport
        );
        assert_eq!(
            results("/api/v1/orders"),
            vec![
                CallResult::Transport(TransportFailure::Connect),
                CallResult::Paused(one_second()),
            ]
        );
        assert_eq!(
            results("POST /oauth2/token"),
            vec![CallResult::Transport(TransportFailure::Connect)]
        );
        assert_eq!(
            results("/openapi-docs/versions.json"),
            vec![CallResult::Transport(TransportFailure::Connect)]
        );
    }
}
