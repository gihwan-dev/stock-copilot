#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use std::time::Duration;

    use application::{Clock, DataAvailability, Fundamentals, SecretValue};
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond,
        OffsetSeconds, Symbol, Timestamp, UnixSeconds, UntrustedText,
    };
    use sources::{
        DartCorpCode, DartCorpCodeMap, DartCorpRecord, DartFundamentalsClient,
        DartPriorStatementsCache, SourceEndpoint, SourceHttpClient, SourceWait,
    };
    use testkit::serve_sequence;

    struct AutoClock {
        waited_nanos: AtomicU64,
    }

    impl AutoClock {
        const fn new() -> Self {
            Self {
                waited_nanos: AtomicU64::new(0),
            }
        }

        fn waited_seconds(&self) -> u64 {
            self.waited_nanos
                .load(Ordering::SeqCst)
                .checked_div(1_000_000_000)
                .unwrap_or(0)
        }
    }

    impl Clock for AutoClock {
        fn now(&self) -> Timestamp {
            let secs =
                1_800_000_000_i64.saturating_add(i64::try_from(self.waited_seconds()).expect("초"));
            Timestamp::from_parts(
                UnixSeconds::new(secs),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("시각")
        }
    }

    impl SourceWait for AutoClock {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let delta = u64::try_from(duration.as_nanos()).expect("나노초");
            self.waited_nanos.fetch_add(delta, Ordering::SeqCst);
            Box::pin(ready(()))
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("런타임")
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn corp_map() -> Arc<DartCorpCodeMap> {
        let rec = DartCorpRecord {
            corp_code: DartCorpCode::try_new("00126380").expect("고유번호"),
            corp_name: UntrustedText::try_new("삼성전자").expect("이름"),
            corp_eng_name: Some(UntrustedText::try_new("SAMSUNG ELECTRONICS").expect("영문명")),
            stock_code: Some(Symbol::try_new("005930").expect("종목코드")),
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

    const COMPLETE_ANNUAL_FIXTURE: &str = r#"{
        "status": "000",
        "message": "정상",
        "list": [
            {"sj_div": "IS", "account_nm": "매출액", "thstrm_amount": "300000", "frmtrm_amount": "260000", "currency": "KRW"},
            {"sj_div": "IS", "account_nm": "영업이익", "thstrm_amount": "45000", "frmtrm_amount": "32000", "currency": "KRW"},
            {"sj_div": "IS", "account_nm": "당기순이익", "thstrm_amount": "36000", "frmtrm_amount": "25000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "자산총계", "thstrm_amount": "450000", "frmtrm_amount": "420000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "자본총계", "thstrm_amount": "350000", "frmtrm_amount": "320000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "현금및현금성자산", "thstrm_amount": "70000", "frmtrm_amount": "60000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "부채총계", "thstrm_amount": "100000", "frmtrm_amount": "100000", "currency": "KRW"},
            {"sj_div": "CF", "account_nm": "영업활동현금흐름", "thstrm_amount": "52000", "frmtrm_amount": "41000", "currency": "KRW"},
            {"sj_div": "CF", "account_nm": "유형자산의 취득", "thstrm_amount": "12000", "frmtrm_amount": "10000", "currency": "KRW"}
        ]
    }"#;

    const INCOMPLETE_PRIOR_FIXTURE: &str = r#"{
        "status": "000",
        "message": "정상",
        "list": [
            {"sj_div": "IS", "account_nm": "매출액", "thstrm_amount": "300000", "frmtrm_amount": "260000", "currency": "KRW"},
            {"sj_div": "IS", "account_nm": "영업이익", "thstrm_amount": "45000", "frmtrm_amount": "-", "currency": "KRW"},
            {"sj_div": "IS", "account_nm": "당기순이익", "thstrm_amount": "36000", "frmtrm_amount": "25000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "자산총계", "thstrm_amount": "450000", "frmtrm_amount": "420000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "자본총계", "thstrm_amount": "350000", "frmtrm_amount": "320000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "현금및현금성자산", "thstrm_amount": "70000", "frmtrm_amount": "60000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "부채총계", "thstrm_amount": "100000", "frmtrm_amount": "100000", "currency": "KRW"},
            {"sj_div": "CF", "account_nm": "영업활동현금흐름", "thstrm_amount": "52000", "frmtrm_amount": "", "currency": "KRW"}
        ]
    }"#;

    const PRIOR_CFS_FIXTURE: &str = r#"{
        "status": "000",
        "message": "정상",
        "list": [
            {"sj_div": "IS", "account_nm": "매출액", "thstrm_amount": "285000", "frmtrm_amount": "240000", "currency": "KRW"},
            {"sj_div": "IS", "account_nm": "영업이익", "thstrm_amount": "38000", "frmtrm_amount": "29000", "currency": "KRW"},
            {"sj_div": "IS", "account_nm": "당기순이익", "thstrm_amount": "30000", "frmtrm_amount": "21000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "자산총계", "thstrm_amount": "430000", "frmtrm_amount": "400000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "자본총계", "thstrm_amount": "330000", "frmtrm_amount": "305000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "현금및현금성자산", "thstrm_amount": "65000", "frmtrm_amount": "55000", "currency": "KRW"},
            {"sj_div": "BS", "account_nm": "부채총계", "thstrm_amount": "100000", "frmtrm_amount": "95000", "currency": "KRW"},
            {"sj_div": "CF", "account_nm": "영업활동현금흐름", "thstrm_amount": "46000", "frmtrm_amount": "37000", "currency": "KRW"},
            {"sj_div": "CF", "account_nm": "유형자산의 취득", "thstrm_amount": "11000", "frmtrm_amount": "9000", "currency": "KRW"}
        ]
    }"#;

    const NO_DATA_FIXTURE: &str = r#"{"status": "013", "message": "조회된 데이타가 없습니다."}"#;

    #[test]
    fn annual_fetch_caches_complete_prior_year_without_second_http_call_or_wait() {
        let server = serve_sequence(vec![json_response(COMPLETE_ANNUAL_FIXTURE)]).expect("서버");
        let clock = Arc::new(AutoClock::new());
        let http = Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(server.port()).expect("엔드포인트"),
                Arc::<AutoClock>::clone(&clock),
                Arc::<AutoClock>::clone(&clock),
                None,
            )
            .expect("클라이언트"),
        );
        let client = DartFundamentalsClient::new(
            http,
            Some(Arc::new(SecretValue::new(b"test-dart-key".to_vec()))),
            corp_map(),
        );
        let symbol = Symbol::try_new("005930").expect("종목코드");
        let rt = runtime();

        let DataAvailability::Available(current) = rt
            .block_on(client.statements(&symbol, date(2025, 12, 31)))
            .expect("당기 조회")
        else {
            panic!("당기 재무가 반환되어야 합니다");
        };
        assert_eq!(current[0].period_end(), date(2025, 12, 31));
        let waited_after_first = clock.waited_seconds();

        let DataAvailability::Available(prior) = rt
            .block_on(client.statements(&symbol, date(2024, 12, 31)))
            .expect("전기 캐시 조회")
        else {
            panic!("전기 재무가 캐시에서 반환되어야 합니다");
        };
        assert_eq!(clock.waited_seconds(), waited_after_first);
        assert_eq!(prior[0].period_end(), date(2024, 12, 31));
        assert_eq!(
            prior[0].lines()[0].fact().value().amount(),
            &Amount::parse(&AmountInput::new("260000")).expect("전기 매출액")
        );

        let calls = server.finish().expect("완료");
        assert_eq!(calls.len(), 1_usize);
    }

    #[test]
    fn ofs_fallback_preserves_cfs_priority_and_reuses_separate_prior_cache_when_prior_cfs_missing()
    {
        let server = serve_sequence(vec![
            json_response(NO_DATA_FIXTURE),
            json_response(COMPLETE_ANNUAL_FIXTURE),
            json_response(NO_DATA_FIXTURE),
        ])
        .expect("서버");
        let clock = Arc::new(AutoClock::new());
        let http = Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(server.port()).expect("엔드포인트"),
                Arc::<AutoClock>::clone(&clock),
                Arc::<AutoClock>::clone(&clock),
                None,
            )
            .expect("클라이언트"),
        );
        let client = DartFundamentalsClient::new(
            http,
            Some(Arc::new(SecretValue::new(b"test-dart-key".to_vec()))),
            corp_map(),
        );
        let symbol = Symbol::try_new("005930").expect("종목코드");
        let rt = runtime();

        let DataAvailability::Available(_) = rt
            .block_on(client.statements(&symbol, date(2025, 12, 31)))
            .expect("별도 당기")
        else {
            panic!("별도 당기 재무가 반환되어야 합니다");
        };
        let DataAvailability::Available(prior) = rt
            .block_on(client.statements(&symbol, date(2024, 12, 31)))
            .expect("별도 전기 캐시")
        else {
            panic!("전기 연결 없음 확인 후 별도 전기 캐시가 반환되어야 합니다");
        };
        assert_eq!(prior[0].period_end(), date(2024, 12, 31));
        assert_eq!(
            prior[0].lines()[0].fact().value().amount(),
            &Amount::parse(&AmountInput::new("260000")).expect("별도 전기 매출액")
        );

        let calls = server.finish().expect("완료");
        assert_eq!(calls.len(), 3_usize);
        let third_request = String::from_utf8_lossy(&calls[2]);
        assert!(third_request.contains("bsns_year=2024"));
        assert!(third_request.contains("fs_div=CFS"));
    }

    #[test]
    fn ofs_fallback_does_not_shadow_existing_prior_year_consolidated_statement() {
        let server = serve_sequence(vec![
            json_response(NO_DATA_FIXTURE),
            json_response(COMPLETE_ANNUAL_FIXTURE),
            json_response(PRIOR_CFS_FIXTURE),
        ])
        .expect("서버");
        let clock = Arc::new(AutoClock::new());
        let http = Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(server.port()).expect("엔드포인트"),
                Arc::<AutoClock>::clone(&clock),
                Arc::<AutoClock>::clone(&clock),
                None,
            )
            .expect("클라이언트"),
        );
        let client = DartFundamentalsClient::new(
            http,
            Some(Arc::new(SecretValue::new(b"test-dart-key".to_vec()))),
            corp_map(),
        );
        let symbol = Symbol::try_new("005930").expect("종목코드");
        let rt = runtime();

        let DataAvailability::Available(_) = rt
            .block_on(client.statements(&symbol, date(2025, 12, 31)))
            .expect("별도 당기")
        else {
            panic!("별도 당기 재무가 반환되어야 합니다");
        };
        let DataAvailability::Available(prior) = rt
            .block_on(client.statements(&symbol, date(2024, 12, 31)))
            .expect("연결 전기")
        else {
            panic!("전기 연결 재무가 우선 반환되어야 합니다");
        };
        assert_eq!(prior[0].period_end(), date(2024, 12, 31));
        assert_eq!(
            prior[0].lines()[0].fact().value().amount(),
            &Amount::parse(&AmountInput::new("285000")).expect("연결 전기 매출액")
        );

        let calls = server.finish().expect("완료");
        assert_eq!(calls.len(), 3_usize);
    }

    #[test]
    fn shared_prior_cache_persists_across_client_instances_and_clears() {
        let server = serve_sequence(vec![
            json_response(COMPLETE_ANNUAL_FIXTURE),
            json_response(COMPLETE_ANNUAL_FIXTURE),
        ])
        .expect("서버");
        let clock = Arc::new(AutoClock::new());
        let http = Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(server.port()).expect("엔드포인트"),
                Arc::<AutoClock>::clone(&clock),
                Arc::<AutoClock>::clone(&clock),
                None,
            )
            .expect("클라이언트"),
        );
        let shared_cache = Arc::new(DartPriorStatementsCache::default());
        let make_client = || {
            DartFundamentalsClient::new(
                Arc::clone(&http),
                Some(Arc::new(SecretValue::new(b"test-dart-key".to_vec()))),
                corp_map(),
            )
            .with_prior_cache(Arc::clone(&shared_cache))
        };
        let symbol = Symbol::try_new("005930").expect("종목코드");
        let rt = runtime();

        let DataAvailability::Available(_) = rt
            .block_on(make_client().statements(&symbol, date(2025, 12, 31)))
            .expect("당기 조회")
        else {
            panic!("당기 재무가 반환되어야 합니다");
        };
        let waited_after_first = clock.waited_seconds();
        let DataAvailability::Available(prior) = rt
            .block_on(make_client().statements(&symbol, date(2024, 12, 31)))
            .expect("공유 캐시 전기 조회")
        else {
            panic!("새 클라이언트 인스턴스에서도 공유 전기 캐시가 적중해야 합니다");
        };
        assert_eq!(clock.waited_seconds(), waited_after_first);
        assert_eq!(prior[0].period_end(), date(2024, 12, 31));

        rt.block_on(shared_cache.clear());
        let DataAvailability::Available(refetched) = rt
            .block_on(make_client().statements(&symbol, date(2024, 12, 31)))
            .expect("초기화 후 재조회")
        else {
            panic!("캐시 초기화 후 HTTP 재조회가 동작해야 합니다");
        };
        assert_eq!(refetched[0].period_end(), date(2024, 12, 31));

        let calls = server.finish().expect("완료");
        assert_eq!(calls.len(), 2_usize);
    }

    #[test]
    fn incomplete_prior_columns_fall_back_to_http_fetch_for_previous_year() {
        let server = serve_sequence(vec![
            json_response(INCOMPLETE_PRIOR_FIXTURE),
            json_response(COMPLETE_ANNUAL_FIXTURE),
        ])
        .expect("서버");
        let clock = Arc::new(AutoClock::new());
        let http = Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(server.port()).expect("엔드포인트"),
                Arc::<AutoClock>::clone(&clock),
                Arc::<AutoClock>::clone(&clock),
                None,
            )
            .expect("클라이언트"),
        );
        let client = DartFundamentalsClient::new(
            http,
            Some(Arc::new(SecretValue::new(b"test-dart-key".to_vec()))),
            corp_map(),
        );
        let symbol = Symbol::try_new("005930").expect("종목코드");
        let rt = runtime();

        let DataAvailability::Available(_) = rt
            .block_on(client.statements(&symbol, date(2025, 12, 31)))
            .expect("당기 조회")
        else {
            panic!("당기 재무가 반환되어야 합니다");
        };
        let DataAvailability::Available(prior) = rt
            .block_on(client.statements(&symbol, date(2024, 12, 31)))
            .expect("전기 폴백 조회")
        else {
            panic!("전기 폴백 재무가 반환되어야 합니다");
        };
        assert_eq!(prior[0].period_end(), date(2024, 12, 31));

        let calls = server.finish().expect("완료");
        assert_eq!(calls.len(), 2_usize);
    }
}
