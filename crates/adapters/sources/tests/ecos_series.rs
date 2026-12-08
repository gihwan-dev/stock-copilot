#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;
    use tokio::sync::mpsc;

    use application::{
        CallResult, Clock, DataAvailability, DiagnosticEvent, DiagnosticsSink, HttpStatusCode,
        InformationError, KeyCheckOutcome, MacroSeries, MacroSeriesId, MacroSource, MacroUnit,
        ResetTime, ResponseMismatch, SecretValue,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, DataSource, DayNumber, MonthNumber,
        Nanosecond, OffsetSeconds, Timestamp, UnixSeconds,
    };
    use sources::{
        EcosMacroClient, EcosSeries, SourceEndpoint, SourceHttpError, SourceWait,
        build_ecos_statistic_url, check_ecos_key, parse_ecos_statistic_search_json,
    };
    use testkit::serve_sequence;

    struct FixedClock(Timestamp);

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    struct NoWait;

    impl SourceWait for NoWait {
        fn wait(
            &self,
            _duration: Duration,
        ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(std::future::ready(()))
        }
    }

    struct CaptureDiagnostics(mpsc::UnboundedSender<String>);

    impl CaptureDiagnostics {
        fn pair() -> (Arc<Self>, mpsc::UnboundedReceiver<String>) {
            let (tx, rx) = mpsc::unbounded_channel();
            (Arc::new(Self(tx)), rx)
        }
    }

    impl DiagnosticsSink for CaptureDiagnostics {
        fn record(&self, event: &DiagnosticEvent) {
            self.0.send(format!("{event:?}")).expect("send");
        }
    }

    fn at_2026_12_06() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_796_537_400),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("ts")
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("date")
    }

    fn amount(raw: &str) -> Amount {
        Amount::parse(&AmountInput::new(raw)).expect("amount")
    }

    fn ok_json(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn status_reply(code: u16) -> Vec<u8> {
        format!("HTTP/1.1 {code} ERR\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .into_bytes()
    }

    struct RecordingWait(AtomicU64);

    impl SourceWait for RecordingWait {
        fn wait(
            &self,
            duration: Duration,
        ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let millis = u64::try_from(duration.as_millis()).expect("ms");
            self.0.fetch_add(millis, Ordering::SeqCst);
            Box::pin(std::future::ready(()))
        }
    }

    #[test]
    fn url_builder_formats_daily_and_monthly_paths_and_rejects_unsafe_keys() {
        let key = SecretValue::new(b"FAKEECOSKEY12345".to_vec());
        let daily = build_ecos_statistic_url(
            EcosSeries::BokBaseRate,
            &key,
            date(2026_i32, 11, 1),
            date(2026_i32, 12, 6),
            100,
        )
        .expect("daily url");
        assert_eq!(
            daily,
            "https://ecos.bok.or.kr/api/StatisticSearch/FAKEECOSKEY12345/json/kr/1/100/722Y001/D/20261101/20261206/0101000"
        );
        let monthly = build_ecos_statistic_url(
            EcosSeries::KrExportIndex,
            &key,
            date(2026_i32, 1, 1),
            date(2026_i32, 11, 30),
            50,
        )
        .expect("monthly url");
        assert!(monthly.ends_with("/403Y001/M/202601/202611/T"));
        let bad = SecretValue::new(b"bad/../../key".to_vec());
        assert_eq!(
            build_ecos_statistic_url(
                EcosSeries::BokBaseRate,
                &bad,
                date(2026_i32, 11, 1),
                date(2026_i32, 12, 6),
                10,
            ),
            Err(SourceHttpError::InvalidCredential)
        );
    }

    #[test]
    fn parser_handles_daily_and_monthly_series() {
        let daily_json = br#"{"StatisticSearch":{"list_total_count":3,"row":[
            {"TIME":"20261204","DATA_VALUE":"3.00","UNIT_NAME":"%"},
            {"TIME":"20261202","DATA_VALUE":"3.25","UNIT_NAME":"%"},
            {"TIME":"20261203","DATA_VALUE":"-","UNIT_NAME":"%"}
        ]}}"#;
        let parsed = parse_ecos_statistic_search_json(
            daily_json,
            EcosSeries::BokBaseRate,
            date(2026_i32, 12, 1),
            date(2026_i32, 12, 6),
        )
        .expect("daily");
        let DataAvailability::Available(rows) = parsed else {
            panic!("expected observations");
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].fact().as_of(), date(2026_i32, 12, 2));
        assert_eq!(rows[0].fact().value().amount(), &amount("3.25"));
        assert_eq!(rows[0].fact().unit(), MacroUnit::Percent);
        assert_eq!(rows[0].fact().source(), &MacroSource::BokEcos);
        assert_eq!(rows[1].fact().as_of(), date(2026_i32, 12, 4));
        assert_eq!(rows[1].fact().value().amount(), &amount("3.00"));

        let monthly_json = br#"{"StatisticSearch":{"list_total_count":2,"row":[
            {"TIME":"202611","DATA_VALUE":"142.8","UNIT_NAME":"2020=100"},
            {"TIME":"202612","DATA_VALUE":"146.1","UNIT_NAME":"2020=100"}
        ]}}"#;
        let monthly = parse_ecos_statistic_search_json(
            monthly_json,
            EcosSeries::KrExportIndex,
            date(2026_i32, 11, 15),
            date(2026_i32, 12, 6),
        )
        .expect("monthly");
        let DataAvailability::Available(m_rows) = monthly else {
            panic!("expected monthly");
        };
        assert_eq!(m_rows.len(), 2);
        assert_eq!(m_rows[0].fact().as_of(), date(2026_i32, 11, 30));
        assert_eq!(m_rows[0].fact().value().amount(), &amount("142.8"));
        assert_eq!(m_rows[1].fact().as_of(), date(2026_i32, 12, 31));
        assert_eq!(m_rows[1].fact().value().amount(), &amount("146.1"));
    }

    #[test]
    fn with_api_key_shares_rate_limiter_across_consecutive_calls() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let body = r#"{"StatisticSearch":{"list_total_count":1,"row":[{"TIME":"20261204","DATA_VALUE":"3.00"}]}}"#;
        let server = serve_sequence(vec![ok_json(body), ok_json(body)]).expect("server");
        let wait = Arc::new(RecordingWait(AtomicU64::new(0)));
        let base = EcosMacroClient::new(
            SourceEndpoint::local(server.port()).expect("local"),
            Arc::new(FixedClock(at_2026_12_06())),
            Arc::<RecordingWait>::clone(&wait),
            None,
        )
        .expect("base");
        let key = Arc::new(SecretValue::new(b"SHAREDPACERKEY".to_vec()));
        let first = base.with_api_key(Some(Arc::clone(&key)));
        let second = base.with_api_key(Some(key));
        let series = MacroSeriesId::try_new(EcosSeries::BokBaseRate.series_id()).expect("id");
        let (from, through) = (date(2026_i32, 12, 1), date(2026_i32, 12, 6));
        let DataAvailability::Available(first_rows) = rt
            .block_on(first.daily_values(&series, from, through))
            .expect("first")
        else {
            panic!("expected available");
        };
        assert_eq!(first_rows.len(), 1);
        assert_eq!(wait.0.load(Ordering::SeqCst), 0);
        let DataAvailability::Available(second_rows) = rt
            .block_on(second.daily_values(&series, from, through))
            .expect("second")
        else {
            panic!("expected available");
        };
        assert_eq!(second_rows.len(), 1);
        assert_eq!(wait.0.load(Ordering::SeqCst), 1_000);
        assert_eq!(server.finish().expect("finish").len(), 2);
    }

    #[test]
    fn parser_maps_ecos_result_codes() {
        let from = date(2026_i32, 12, 1);
        let through = date(2026_i32, 12, 6);
        let no_data = br#"{"RESULT":{"CODE":"INFO-200","MESSAGE":"no data"}}"#;
        assert_eq!(
            parse_ecos_statistic_search_json(no_data, EcosSeries::UsdKrw, from, through)
                .expect("no data"),
            DataAvailability::NoData
        );
        let bad_key = br#"{"RESULT":{"CODE":"INFO-100","MESSAGE":"bad key"}}"#;
        assert_eq!(
            parse_ecos_statistic_search_json(bad_key, EcosSeries::UsdKrw, from, through),
            Err(InformationError::InvalidResponse(
                ResponseMismatch::Validation
            ))
        );
        let outage = br#"{"RESULT":{"CODE":"ERROR-600","MESSAGE":"db error"}}"#;
        assert_eq!(
            parse_ecos_statistic_search_json(outage, EcosSeries::UsdKrw, from, through),
            Err(InformationError::Unavailable(ResetTime::NotProvided))
        );
    }

    fn drain_events(rx: &mut mpsc::UnboundedReceiver<String>) -> Vec<String> {
        let mut events = Vec::new();
        while let Ok(item) = rx.try_recv() {
            events.push(item);
        }
        events
    }

    #[test]
    fn client_skips_http_without_key_and_fetches_with_redacted_diagnostics_when_configured() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let server = serve_sequence(vec![ok_json(
            r#"{"StatisticSearch":{"list_total_count":1,"row":[{"TIME":"20261204","DATA_VALUE":"3.15"}]}}"#,
        )])
        .expect("server");
        let endpoint = SourceEndpoint::local(server.port()).expect("local");
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(at_2026_12_06()));
        let wait: Arc<dyn SourceWait> = Arc::new(NoWait);
        let series = MacroSeriesId::try_new(EcosSeries::KrBond10Y.series_id()).expect("id");
        let (from, through) = (date(2026_i32, 12, 1), date(2026_i32, 12, 6));
        let unconfigured =
            EcosMacroClient::new(endpoint, Arc::clone(&clock), Arc::clone(&wait), None)
                .expect("client");
        assert_eq!(
            rt.block_on(unconfigured.daily_values(&series, from, through))
                .expect("unconfigured"),
            DataAvailability::NotConfigured
        );
        let secret = "ECOS_SECRET_DO_NOT_LOG_987";
        let (diag, mut diag_rx) = CaptureDiagnostics::pair();
        let configured = EcosMacroClient::new(
            endpoint,
            clock,
            wait,
            Some(Arc::new(SecretValue::new(secret.as_bytes().to_vec()))),
        )
        .expect("configured")
        .with_diagnostics(Arc::<CaptureDiagnostics>::clone(&diag));
        assert!(!format!("{configured:?}").contains(secret));
        let DataAvailability::Available(values) = rt
            .block_on(configured.daily_values(&series, from, through))
            .expect("fetched")
        else {
            panic!("expected available");
        };
        assert_eq!(values.len(), 1);
        assert_eq!(values[0].fact().value().amount(), &amount("3.15"));
        assert_eq!(values[0].fact().source(), &MacroSource::BokEcos);
        let recorded = server.finish().expect("finish");
        assert_eq!(recorded.len(), 1);
        assert!(
            String::from_utf8_lossy(&recorded[0]).contains(
                "/api/StatisticSearch/ECOS_SECRET_DO_NOT_LOG_987/json/kr/1/1000/817Y002/D/"
            )
        );
        let events = drain_events(&mut diag_rx);
        assert_eq!(events.len(), 1);
        assert!(!events[0].contains(secret));
        assert!(events[0].contains(&format!("{:?}", DataSource::BankOfKorea)));
        assert!(events[0].contains("ecos.bok.or.kr"));
        assert!(events[0].contains(&format!(
            "{:?}",
            CallResult::Status(HttpStatusCode::new(200))
        )));
    }

    #[test]
    fn key_probe_classifies_confirmed_empty_window_rejected_and_rate_limited() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let server = serve_sequence(vec![
            ok_json(r#"{"StatisticSearch":{"list_total_count":1,"row":[{"TIME":"20261204","DATA_VALUE":"3.00"}]}}"#),
            ok_json(r#"{"RESULT":{"CODE":"INFO-200","MESSAGE":"no data"}}"#),
            ok_json(r#"{"RESULT":{"CODE":"INFO-100","MESSAGE":"invalid key"}}"#),
            status_reply(429),
        ])
        .expect("server");
        let endpoint = SourceEndpoint::local(server.port()).expect("local");
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(at_2026_12_06()));
        let wait: Arc<dyn SourceWait> = Arc::new(NoWait);
        let probe = |secret: &[u8]| {
            rt.block_on(check_ecos_key(
                endpoint,
                Arc::clone(&clock),
                Arc::clone(&wait),
                None,
                SecretValue::new(secret.to_vec()),
            ))
        };
        assert_eq!(probe(b"ECOSPROBEKEY01"), KeyCheckOutcome::Confirmed);
        assert_eq!(probe(b"ECOSPROBEKEY01"), KeyCheckOutcome::Confirmed);
        assert_eq!(probe(b"ECOSPROBEKEY01"), KeyCheckOutcome::KeyRejected);
        assert_eq!(probe(b"ECOSPROBEKEY01"), KeyCheckOutcome::RateLimited);
        assert_eq!(probe(b"bad key/slash"), KeyCheckOutcome::KeyRejected);
        assert_eq!(server.finish().expect("finish").len(), 4);
    }
}
