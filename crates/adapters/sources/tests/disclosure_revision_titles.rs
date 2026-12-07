#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::Arc;
    use std::time::Duration;

    use application::{Clock, DataAvailability, SecretValue};
    use domain::{
        CalendarDate, CalendarYear, DayNumber, DisclosureRevision, MonthNumber, Nanosecond,
        OffsetSeconds, Timestamp, UnixSeconds, disclosure_revision,
    };
    use sources::{DartDisclosureClient, SourceEndpoint, SourceHttpClient, SourceWait};
    use testkit::serve_sequence;

    struct StillClock;

    impl Clock for StillClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_parts(
                UnixSeconds::new(1_800_000_000),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("시각")
        }
    }

    impl SourceWait for StillClock {
        fn wait(&self, _duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(ready(()))
        }
    }

    const KIND_RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel><title>KIND 오늘의 공시</title>
<item>
  <title><![CDATA[[유]삼성전자 [기재정정]단일판매·공급계약체결]]></title>
  <link>https://kind.krx.co.kr/common/disclsviewer.do?method=search&amp;acptno=20261111000749</link>
  <pubDate>Wed, 11 Nov 2026 16:40:00 +0900</pubDate>
  <author>삼성전자</author>
  <category>수시공시</category>
</item>
<item>
  <title><![CDATA[[코]알파코드 [정정]매매거래정지]]></title>
  <link>https://kind.krx.co.kr/common/disclsviewer.do?method=search&amp;acptno=20261111000812</link>
  <pubDate>Wed, 11 Nov 2026 16:45:00 +0900</pubDate>
  <author>(주)알파코드</author>
  <category>수시공시</category>
</item>
<item>
  <title><![CDATA[[유]삼성전자 매매거래정지]]></title>
  <link>https://kind.krx.co.kr/common/disclsviewer.do?method=search&amp;acptno=20261111000900</link>
  <pubDate>Wed, 11 Nov 2026 16:50:00 +0900</pubDate>
  <author>삼성전자</author>
  <category>수시공시</category>
</item>
</channel></rss>"#;

    const DART_LIST: &str = r#"{
        "status": "000",
        "message": "정상",
        "page_no": 1,
        "page_count": 100,
        "total_count": 3,
        "total_page": 1,
        "list": [
            {
                "corp_cls": "Y",
                "corp_name": "삼성전자",
                "corp_code": "00126380",
                "stock_code": "005930",
                "report_nm": "[기재정정]단일판매ㆍ공급계약체결",
                "rcept_no": "20261111800200",
                "flr_nm": "삼성전자",
                "rcept_dt": "20261111",
                "rm": "유"
            },
            {
                "corp_cls": "K",
                "corp_name": "알파종목",
                "corp_code": "00999999",
                "stock_code": "0153R0",
                "report_nm": "[첨부정정]유상증자결정",
                "rcept_no": "20261111900300",
                "flr_nm": "알파종목",
                "rcept_dt": "20261111",
                "rm": "유"
            },
            {
                "corp_cls": "Y",
                "corp_name": "삼성전자",
                "corp_code": "00126380",
                "stock_code": "005930",
                "report_nm": "단일판매ㆍ공급계약체결",
                "rcept_no": "20261111800100",
                "flr_nm": "삼성전자",
                "rcept_dt": "20261111",
                "rm": "유"
            }
        ]
    }"#;

    fn json_response(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json; charset=utf-8\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn day() -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(11),
            DayNumber::new(11),
        )
        .expect("날짜")
    }

    #[test]
    fn kind_titles_with_a_market_tag_and_company_name_are_read_as_corrections() {
        let entries = sources::parse_kind_rss(KIND_RSS.as_bytes()).expect("공시");
        let revisions: Vec<DisclosureRevision> = entries
            .iter()
            .map(|entry| disclosure_revision(entry.disclosure().collected().title()))
            .collect();
        assert_eq!(
            revisions,
            vec![
                DisclosureRevision::Correction,
                DisclosureRevision::Correction,
                DisclosureRevision::Original,
            ]
        );
    }

    #[test]
    fn dart_titles_built_from_the_company_and_report_names_are_read_as_corrections() {
        let server = serve_sequence(vec![json_response(DART_LIST)]).expect("서버");
        let clock = Arc::new(StillClock);
        let waits = Arc::clone(&clock);
        let client = Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(server.port()).expect("주소"),
                waits,
                clock,
                None,
            )
            .expect("클라이언트"),
        );
        let secret = Arc::new(SecretValue::new(b"dart-test-key-0123456789".to_vec()));
        let dart = DartDisclosureClient::new(client, Some(secret));
        let DataAvailability::Available(page) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("런타임")
            .block_on(dart.fetch_page(day(), day(), 1))
            .expect("목록")
        else {
            panic!("목록이 와야 한다");
        };
        let titled: Vec<(String, DisclosureRevision)> = page
            .entries()
            .iter()
            .map(|entry| {
                let title = entry.disclosure().collected().title();
                (
                    title.as_untrusted_str().to_owned(),
                    disclosure_revision(title),
                )
            })
            .collect();
        assert_eq!(
            titled,
            vec![
                (
                    "삼성전자 - [기재정정]단일판매ㆍ공급계약체결".to_owned(),
                    DisclosureRevision::Correction,
                ),
                (
                    "알파종목 - [첨부정정]유상증자결정".to_owned(),
                    DisclosureRevision::Correction,
                ),
                (
                    "삼성전자 - 단일판매ㆍ공급계약체결".to_owned(),
                    DisclosureRevision::Original,
                ),
            ]
        );
        let _captured = server.finish().expect("요청");
    }
}
