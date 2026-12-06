#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{CallResult, Clock, DiagnosticEvent, DiagnosticsSink, HttpStatusCode};
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use sources::{
        HttpDataSource, SourceEndpoint, SourceFetch, SourceFetchOutcome, SourceHttpClient,
        SourceHttpError, SourceWait,
    };
    use testkit::serve_sequence;

    const DART_URL: &str = "https://opendart.fss.or.kr/api/list.json?bgn_de=20261206";
    const KIND_URL: &str =
        "https://kind.krx.co.kr/disclosure/rsstodaydistribute.do?currentPageSize=100";

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_parts(
                UnixSeconds::new(1_796_537_400),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("시각")
        }
    }

    impl SourceWait for FixedClock {
        fn wait(&self, _duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(ready(()))
        }
    }

    #[derive(Default)]
    struct Calls(RwLock<Vec<CallResult>>);

    impl DiagnosticsSink for Calls {
        fn record(&self, event: &DiagnosticEvent) {
            if let DiagnosticEvent::SourceCall(call) = event {
                self.0.write().expect("기록").push(call.result);
            }
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
    }

    fn client(port: u16) -> SourceHttpClient {
        SourceHttpClient::new(
            SourceEndpoint::local(port).expect("endpoint"),
            Arc::new(FixedClock),
            Arc::new(FixedClock),
            None,
        )
        .expect("client")
    }

    fn response(status: &str, extra: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn header_lines(raw: &[u8]) -> Vec<String> {
        String::from_utf8_lossy(raw)
            .lines()
            .map(str::to_ascii_lowercase)
            .collect()
    }

    #[test]
    fn opendart_goes_through_the_pinned_client_and_other_hosts_stay_on_the_shared_client() {
        let server = serve_sequence(vec![
            response("200 OK", "", r#"{"status":"013"}"#),
            response("200 OK", "", "<rss/>"),
        ])
        .expect("server");
        let http = client(server.port());
        let rt = runtime();
        let dart = rt
            .block_on(http.fetch(&SourceFetch::new(
                HttpDataSource::DartDisclosureApi,
                DART_URL,
            )))
            .expect("dart");
        let kind = rt
            .block_on(http.fetch(&SourceFetch::new(HttpDataSource::KindDisclosure, KIND_URL)))
            .expect("kind");
        let SourceFetchOutcome::Modified(dart_payload) = dart else {
            panic!("dart body");
        };
        assert_eq!(dart_payload.body(), br#"{"status":"013"}"#);
        let SourceFetchOutcome::Modified(kind_payload) = kind else {
            panic!("kind body");
        };
        assert_eq!(kind_payload.body(), b"<rss/>");
        let requests = server.finish().expect("requests");
        let dart_request = header_lines(requests.first().expect("dart request"));
        let kind_request = header_lines(requests.get(1).expect("kind request"));
        assert!(
            dart_request
                .first()
                .is_some_and(|line| line.starts_with("get /api/list.json?bgn_de=20261206 ")),
            "{dart_request:?}"
        );
        assert!(
            dart_request.contains(&String::from("host: opendart.fss.or.kr")),
            "{dart_request:?}"
        );
        assert!(
            dart_request.contains(&String::from("connection: close")),
            "{dart_request:?}"
        );
        assert!(
            kind_request
                .iter()
                .any(|line| line.starts_with("host: 127.0.0.1:")),
            "{kind_request:?}"
        );
    }

    #[test]
    fn the_pinned_path_blocks_redirects_and_honours_retry_after() {
        let server = serve_sequence(vec![
            response("302 Found", "Location: https://example.com/\r\n", ""),
            response("429 Too Many Requests", "Retry-After: 7\r\n", ""),
        ])
        .expect("server");
        let rt = runtime();
        let fetch = SourceFetch::new(HttpDataSource::DartDisclosureApi, DART_URL);
        assert_eq!(
            rt.block_on(client(server.port()).fetch(&fetch)),
            Err(SourceHttpError::RedirectBlocked)
        );
        assert_eq!(
            rt.block_on(client(server.port()).fetch(&fetch)),
            Ok(SourceFetchOutcome::HttpFailure {
                status: 429,
                retry_after_seconds: Some(7),
            })
        );
        let requests = server.finish().expect("requests");
        assert_eq!(requests.len(), 2);
    }

    #[test]
    fn the_pinned_path_refuses_an_oversized_body_after_recording_its_status() {
        let oversized = 8_388_609_usize;
        let mut reply =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {oversized}\r\nConnection: close\r\n\r\n")
                .into_bytes();
        reply.extend(vec![b'a'; oversized]);
        let server = serve_sequence(vec![reply]).expect("server");
        let calls = Arc::new(Calls::default());
        let http = client(server.port()).with_diagnostics(Arc::<Calls>::clone(&calls));
        let outcome = runtime().block_on(http.fetch(&SourceFetch::new(
            HttpDataSource::DartDisclosureApi,
            DART_URL,
        )));
        assert_eq!(outcome, Err(SourceHttpError::ResponseTooLarge));
        assert_eq!(
            calls.0.read().expect("기록").clone(),
            vec![CallResult::Status(HttpStatusCode::new(200))]
        );
        match server.finish() {
            Ok(_) | Err(_) => {}
        }
    }
}
