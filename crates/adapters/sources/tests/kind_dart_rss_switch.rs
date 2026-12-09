#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use std::time::Duration;

    use application::{Clock, DataAvailability, FeedCursor, NewsFeed};
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use sources::{
        DartRssFallback, DartRssFallbackFuture, DartRssSwitch, KindDisclosureClient,
        KindDisclosureFeed, KindFetchWindow, SourceEndpoint, SourceHttpClient, SourceWait,
    };
    use testkit::serve_sequence;

    struct AutoClock(AtomicU64);

    impl Clock for AutoClock {
        fn now(&self) -> Timestamp {
            let secs = 1_800_000_000_i64.saturating_add(
                i64::try_from(
                    self.0
                        .load(Ordering::SeqCst)
                        .checked_div(1_000_000_000)
                        .expect("div"),
                )
                .expect("sec"),
            );
            Timestamp::from_parts(
                UnixSeconds::new(secs),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("ts")
        }
    }

    impl SourceWait for AutoClock {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let delta = u64::try_from(duration.as_nanos()).expect("nanos");
            self.0.fetch_add(delta, Ordering::SeqCst);
            Box::pin(ready(()))
        }
    }

    struct FixedDartRssSwitch(DartRssFallback);

    impl DartRssSwitch for FixedDartRssSwitch {
        fn dart_rss_fallback(&self) -> DartRssFallbackFuture<'_> {
            Box::pin(ready(self.0))
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
    }

    fn make_client(port: u16) -> Arc<SourceHttpClient> {
        let clock = Arc::new(AutoClock(AtomicU64::new(0)));
        let clock_copy = Arc::clone(&clock);
        Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(port).expect("endpoint"),
                clock_copy,
                clock,
                None,
            )
            .expect("client"),
        )
    }

    fn ok_response(content_type: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn status_response(status_line: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn dart_rss_sample() -> &'static str {
        r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0"><channel>
<item>
<title>삼성전자 - 주요사항보고서</title>
<link>https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261209000123</link>
<pubDate>Wed, 09 Dec 2026 09:30:00 +0900</pubDate>
</item>
</channel></rss>"#
    }

    #[test]
    fn disabled_dart_rss_switch_blocks_fallback_when_kind_fails() {
        let server =
            serve_sequence(vec![status_response("404 Not Found", "kind down")]).expect("server");
        let feed = KindDisclosureFeed::new(
            KindDisclosureClient::new(make_client(server.port())),
            KindFetchWindow::Regular,
        )
        .with_dart_rss_switch(Arc::new(FixedDartRssSwitch(DartRssFallback::Disabled)));

        let result = runtime().block_on(feed.new_items(FeedCursor::Start));
        let err = result.expect_err("KIND 실패 시 DART RSS 폴백이 차단되어야 한다");
        let _debug = format!("{err:?}");
        let recorded = server.finish().expect("server");
        assert_eq!(recorded.len(), 1_usize);
        assert!(String::from_utf8_lossy(&recorded[0]).contains("rsstodaydistribute.do"));
    }

    #[test]
    fn allowed_dart_rss_switch_falls_back_when_kind_fails() {
        let server = serve_sequence(vec![
            status_response("404 Not Found", "kind down"),
            ok_response("application/xml", dart_rss_sample()),
        ])
        .expect("server");
        let feed = KindDisclosureFeed::new(
            KindDisclosureClient::new(make_client(server.port())),
            KindFetchWindow::Regular,
        )
        .with_dart_rss_switch(Arc::new(FixedDartRssSwitch(DartRssFallback::Allowed)));

        let result = runtime()
            .block_on(feed.new_items(FeedCursor::Start))
            .expect("DART RSS 폴백 성공");
        match result {
            DataAvailability::Available((items, _cursor)) => {
                assert_eq!(items.len(), 1_usize);
            }
            DataAvailability::NoData | DataAvailability::NotConfigured => {
                panic!("폴백 공시 1건을 기대했다");
            }
        }
        let recorded = server.finish().expect("server");
        assert_eq!(recorded.len(), 2_usize);
        assert!(String::from_utf8_lossy(&recorded[1]).contains("todayRSS.xml"));
    }
}
