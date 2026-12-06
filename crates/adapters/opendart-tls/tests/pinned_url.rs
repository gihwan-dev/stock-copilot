#[cfg(test)]
mod tests {
    use opendart_tls::{PinnedFailure, PinnedHost, PinnedUrl};

    #[test]
    fn only_https_opendart_urls_are_pinned() {
        let pinned = PinnedUrl::parse("https://opendart.fss.or.kr/api/list.json?page_no=1")
            .expect("opendart");
        assert_eq!(pinned.host(), PinnedHost::OpenDart);
        let upper =
            PinnedUrl::parse("https://OPENDART.fss.or.kr:443/api/list.json").expect("대문자");
        assert_eq!(upper.host(), PinnedHost::OpenDart);
    }

    #[test]
    fn every_other_host_or_shape_is_refused() {
        for raw in [
            "http://opendart.fss.or.kr/api/list.json",
            "https://dart.fss.or.kr/api/list.json",
            "https://engopendart.fss.or.kr/api/list.json",
            "https://opendart.fss.or.kr.example.com/api/list.json",
            "https://example.com/opendart.fss.or.kr/api/list.json",
            "https://opendart.fss.or.kr@example.com/api/list.json",
            "https://user@opendart.fss.or.kr/api/list.json",
            "https://opendart.fss.or.kr:8443/api/list.json",
            "https://api.stlouisfed.org/fred/series/observations",
            "http://127.0.0.1:8080/api/list.json",
            "/api/list.json",
            "not a url",
        ] {
            assert_eq!(
                PinnedUrl::parse(raw).map(|url| url.host()),
                Err(PinnedFailure::OtherHost),
                "{raw}"
            );
        }
    }

    #[test]
    fn debug_output_hides_the_query() {
        let pinned =
            PinnedUrl::parse("https://opendart.fss.or.kr/api/list.json?crtfc_key=fake-value")
                .expect("opendart");
        let shown = format!("{pinned:?}");
        assert!(!shown.contains("fake-value"), "{shown}");
    }
}
