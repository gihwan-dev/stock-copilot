#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use std::time::Duration;

    use application::{
        Clock, DataAvailability, FinancialSource, FinancialUnit, Fundamentals, SecretValue,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond,
        OffsetSeconds, Symbol, Timestamp, UnixSeconds, UntrustedText,
    };
    use sources::{
        DartCorpCode, DartCorpCodeMap, DartCorpRecord, DartFundamentalsClient, SourceEndpoint,
        SourceHttpClient, SourceWait, parse_dart_share_count,
    };
    use testkit::{ConnectionObservation, ConnectionProbe, serve_sequence};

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

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
    }

    fn make_client(port: u16) -> Arc<SourceHttpClient> {
        let clock = Arc::new(AutoClock(AtomicU64::new(0)));
        let shared: Arc<dyn Clock> = Arc::<AutoClock>::clone(&clock);
        Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(port).expect("endpoint"),
                shared,
                clock,
                None,
            )
            .expect("client"),
        )
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("date")
    }

    fn corp_map() -> Arc<DartCorpCodeMap> {
        let rec = DartCorpRecord {
            corp_code: DartCorpCode::try_new("00126380").expect("corp"),
            corp_name: UntrustedText::try_new("삼성전자").expect("name"),
            corp_eng_name: None,
            stock_code: Some(Symbol::try_new("005930").expect("sym")),
            modify_date: date(2026, 11, 1),
        };
        Arc::new(DartCorpCodeMap::from_records(vec![rec], 0))
    }

    fn json_response(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json; charset=utf-8\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    const SHARES_FIXTURE: &str = r#"{
        "status": "000",
        "message": "정상",
        "list": [
            {"se": "보통주", "istc_totqy": "5,969,782,550", "distb_stock_co": "5,919,637,922"},
            {"se": "우선주", "istc_totqy": "822,886,700", "distb_stock_co": "815,974,664"},
            {"se": "합계", "istc_totqy": "6,792,669,250", "distb_stock_co": "6,735,612,586"}
        ]
    }"#;

    fn amount(text: &str) -> Amount {
        Amount::parse(&AmountInput::new(text)).expect("amount")
    }

    #[test]
    fn share_count_reads_common_floating_shares_with_the_dart_key() {
        let server = serve_sequence(vec![json_response(SHARES_FIXTURE)]).expect("server");
        let client = DartFundamentalsClient::new(
            make_client(server.port()),
            Some(Arc::new(SecretValue::new(b"test-dart-key-123".to_vec()))),
            corp_map(),
        );
        let symbol = Symbol::try_new("005930").expect("sym");
        let DataAvailability::Available(fact) = runtime()
            .block_on(client.share_count(&symbol, date(2025, 12, 31)))
            .expect("shares")
        else {
            panic!("expected share count");
        };
        assert_eq!(fact.value().amount(), &amount("5919637922"));
        assert_eq!(fact.unit(), FinancialUnit::Count);
        assert_eq!(fact.source(), FinancialSource::Dart);
        let calls = server.finish().expect("finish");
        assert_eq!(calls.len(), 1_usize);
        let wire = std::str::from_utf8(&calls[0]).expect("utf8");
        assert!(wire.contains("/api/stockTotqySttus.json?"), "{wire}");
        assert!(wire.contains("bsns_year=2025&reprt_code=11011"), "{wire}");
        assert!(wire.contains("crtfc_key=test-dart-key-123"), "{wire}");
    }

    #[test]
    fn share_count_without_key_or_common_row_never_invents_a_number() {
        let probe = ConnectionProbe::bind().expect("probe");
        let keyless =
            DartFundamentalsClient::new(make_client(probe.port().expect("port")), None, corp_map());
        let symbol = Symbol::try_new("005930").expect("sym");
        assert_eq!(
            runtime().block_on(keyless.share_count(&symbol, date(2025, 12, 31))),
            Ok(DataAvailability::NotConfigured)
        );
        assert_eq!(
            probe.observe().expect("probe"),
            ConnectionObservation::NoConnection
        );
        let preferred_only =
            r#"{"status":"000","list":[{"se":"우선주","istc_totqy":"10","distb_stock_co":"10"}]}"#;
        assert_eq!(
            parse_dart_share_count(date(2025, 12, 31), preferred_only.as_bytes()),
            Ok(DataAvailability::NoData)
        );
        let issued_only = r#"{"status":"000","list":[{"se":"보통주","istc_totqy":"1,000","distb_stock_co":"-"}]}"#;
        let DataAvailability::Available(fact) =
            parse_dart_share_count(date(2025, 12, 31), issued_only.as_bytes()).expect("parse")
        else {
            panic!("issued fallback");
        };
        assert_eq!(fact.value().amount(), &amount("1000"));
        let no_data = r#"{"status":"013","message":"조회된 데이타가 없습니다."}"#;
        assert_eq!(
            parse_dart_share_count(date(2025, 12, 31), no_data.as_bytes()),
            Ok(DataAvailability::NoData)
        );
    }
}
