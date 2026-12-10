#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{
        Clock, DiagnosticEvent, DiagnosticText, DiagnosticsSink, Fundamentals, ParseDropReason,
        SecretValue,
    };
    use domain::{
        CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond, OffsetSeconds, Symbol,
        Timestamp, UnixSeconds, UntrustedText,
    };
    use sources::{
        DartCorpCode, DartCorpCodeMap, DartCorpRecord, DartFundamentalsClient, SourceEndpoint,
        SourceHttpClient, SourceWait,
    };
    use testkit::serve_sequence;

    struct AutoClock(AtomicU64);

    impl Clock for AutoClock {
        fn now(&self) -> Timestamp {
            let elapsed = self.0.load(Ordering::SeqCst).div_euclid(1_000_000_000_u64);
            Timestamp::from_parts(
                UnixSeconds::new(
                    1_796_000_000_i64.saturating_add(i64::try_from(elapsed).expect("초")),
                ),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("시각")
        }
    }

    impl SourceWait for AutoClock {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let delta = u64::try_from(duration.as_nanos()).expect("나노초");
            self.0.fetch_add(delta, Ordering::SeqCst);
            Box::pin(std::future::ready(()))
        }
    }

    #[derive(Default)]
    struct CaptureSink(RwLock<Vec<DiagnosticEvent>>);

    impl DiagnosticsSink for CaptureSink {
        fn record(&self, event: &DiagnosticEvent) {
            self.0.write().expect("잠금").push(event.clone());
        }
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn json_http(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn bank_client(port: u16, sink: &Arc<CaptureSink>) -> DartFundamentalsClient {
        let clock = Arc::new(AutoClock(AtomicU64::new(0)));
        let clock_ref: Arc<dyn Clock> = Arc::<AutoClock>::clone(&clock);
        let wait_ref: Arc<dyn SourceWait> = Arc::<AutoClock>::clone(&clock);
        let shared_sink: Arc<dyn DiagnosticsSink> = Arc::<CaptureSink>::clone(sink);
        let http = Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(port).expect("로컬"),
                clock_ref,
                wait_ref,
                None,
            )
            .expect("클라이언트")
            .with_diagnostics(shared_sink),
        );
        DartFundamentalsClient::new(
            http,
            Some(Arc::new(SecretValue::new(b"dart-key".to_vec()))),
            Arc::new(DartCorpCodeMap::from_records(
                vec![DartCorpRecord {
                    corp_code: DartCorpCode::try_new("00688996").expect("법인코드"),
                    corp_name: UntrustedText::try_new("가나다은행").expect("기업명"),
                    corp_eng_name: None,
                    stock_code: Some(Symbol::try_new("105560").expect("심볼")),
                    modify_date: date(2025, 1, 1),
                }],
                0,
            )),
        )
    }

    fn unmapped_details(sink: &CaptureSink) -> Vec<DiagnosticText> {
        sink.0
            .read()
            .expect("잠금")
            .iter()
            .filter_map(|event| {
                if let DiagnosticEvent::ParseDrop(drop) = event
                    && drop.reason == ParseDropReason::UnmappedAccountLabel
                {
                    Some(drop.detail.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn a_dart_statement_missing_core_accounts_names_the_symbol_in_its_diagnostic() {
        let server = serve_sequence(vec![json_http(
            r#"{"status":"000","list":[
                {"sj_div":"BS","account_nm":"자산총계","thstrm_amount":"700000","currency":"KRW"},
                {"sj_div":"IS","account_nm":"순이자이익","thstrm_amount":"12000","currency":"KRW"}
            ]}"#,
        )])
        .expect("서버");
        let sink = Arc::new(CaptureSink::default());
        let client = bank_client(server.port(), &sink);
        let symbol = Symbol::try_new("105560").expect("심볼");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("런타임");
        let _read = runtime.block_on(client.statements(&symbol, date(2025, 12, 31)));
        assert_eq!(
            unmapped_details(&sink),
            vec![DiagnosticText::new(
                "dart-missing-core-accounts symbol=105560"
            )]
        );
        let _calls = server.finish().expect("서버 종료");
    }
}
