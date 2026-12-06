#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::Arc;
    use std::time::Duration;

    use application::{Clock, KeyCheckOutcome, SecretValue};
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use sources::{SourceEndpoint, SourceHttpClient, SourceWait, check_dart_key, check_fred_key};
    use testkit::serve_sequence;

    const FAKE_KEY: &[u8] = b"fakekey0123456789abcdef";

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

    fn response(status: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn dart_check(reply: Vec<u8>) -> (KeyCheckOutcome, String) {
        let server = serve_sequence(vec![reply]).expect("server");
        let http = client(server.port());
        let outcome =
            runtime().block_on(check_dart_key(&http, SecretValue::new(FAKE_KEY.to_vec())));
        let requests = server.finish().expect("requests");
        let first = requests
            .first()
            .map_or_else(String::new, |raw| String::from_utf8_lossy(raw).into_owned());
        (outcome, first)
    }

    fn fred_check(reply: Vec<u8>) -> (KeyCheckOutcome, String) {
        let server = serve_sequence(vec![reply]).expect("server");
        let http = client(server.port());
        let outcome =
            runtime().block_on(check_fred_key(&http, SecretValue::new(FAKE_KEY.to_vec())));
        let requests = server.finish().expect("requests");
        let first = requests
            .first()
            .map_or_else(String::new, |raw| String::from_utf8_lossy(raw).into_owned());
        (outcome, first)
    }

    #[test]
    fn dart_check_asks_one_row_of_today_with_the_key_as_crtfc_key() {
        let (outcome, request) = dart_check(response(
            "200 OK",
            r#"{"status":"013","message":"조회된 데이타가 없습니다."}"#,
        ));
        assert_eq!(
            outcome,
            KeyCheckOutcome::Confirmed,
            "데이터 없음은 키가 맞다는 뜻이다"
        );
        let line = request.lines().next().expect("요청 줄");
        assert!(line.starts_with("GET /api/list.json?"), "{line}");
        assert!(line.contains("bgn_de=20261206&end_de=20261206"), "{line}");
        assert!(line.contains("page_count=1"), "{line}");
        assert!(line.contains("crtfc_key=fakekey0123456789abcdef"), "{line}");
    }

    #[test]
    fn dart_status_codes_become_readable_outcomes() {
        for (status, expected) in [
            ("000", KeyCheckOutcome::Confirmed),
            ("013", KeyCheckOutcome::Confirmed),
            ("010", KeyCheckOutcome::KeyRejected),
            ("011", KeyCheckOutcome::KeyRejected),
            ("012", KeyCheckOutcome::IpBlocked),
            ("020", KeyCheckOutcome::QuotaExceeded),
            ("901", KeyCheckOutcome::AccountAction),
            ("800", KeyCheckOutcome::ServiceTrouble),
            ("900", KeyCheckOutcome::ServiceTrouble),
        ] {
            let body = format!(r#"{{"status":"{status}","message":"-"}}"#);
            let (outcome, _request) = dart_check(response("200 OK", &body));
            assert_eq!(outcome, expected, "status {status}");
        }
    }

    #[test]
    fn dart_http_failures_and_broken_bodies_are_not_key_success() {
        for (reply, expected) in [
            (
                response("500 Internal Server Error", "{}"),
                KeyCheckOutcome::ServiceTrouble,
            ),
            (
                response("429 Too Many Requests", "{}"),
                KeyCheckOutcome::RateLimited,
            ),
            (
                response("403 Forbidden", "{}"),
                KeyCheckOutcome::KeyRejected,
            ),
            (
                response("200 OK", "<html>점검</html>"),
                KeyCheckOutcome::ServiceTrouble,
            ),
        ] {
            let (outcome, _request) = dart_check(reply);
            assert_eq!(outcome, expected);
        }
    }

    #[test]
    fn fred_check_sends_the_key_as_api_key_and_reads_http_status() {
        let (outcome, request) = fred_check(response("200 OK", r#"{"observations":[]}"#));
        assert_eq!(outcome, KeyCheckOutcome::Confirmed);
        let line = request.lines().next().expect("요청 줄");
        assert!(line.starts_with("GET /fred/series/observations?"), "{line}");
        assert!(line.contains("api_key=fakekey0123456789abcdef"), "{line}");
        for (reply, expected) in [
            (
                response("400 Bad Request", r#"{"error_code":400}"#),
                KeyCheckOutcome::KeyRejected,
            ),
            (
                response("429 Too Many Requests", "{}"),
                KeyCheckOutcome::RateLimited,
            ),
            (
                response("503 Service Unavailable", "{}"),
                KeyCheckOutcome::ServiceTrouble,
            ),
        ] {
            let (found, _request) = fred_check(reply);
            assert_eq!(found, expected);
        }
    }

    #[test]
    fn a_closed_port_is_unreachable_and_a_malformed_key_is_refused_before_any_call() {
        let closed = serve_sequence(Vec::new()).expect("server");
        let port = closed.port();
        let _none = closed.finish().expect("closed");
        let http = client(port);
        let rt = runtime();
        assert_eq!(
            rt.block_on(check_dart_key(&http, SecretValue::new(FAKE_KEY.to_vec()))),
            KeyCheckOutcome::Unreachable
        );
        assert_eq!(
            rt.block_on(check_fred_key(&http, SecretValue::new(b"bad key".to_vec()))),
            KeyCheckOutcome::KeyRejected
        );
    }
}
