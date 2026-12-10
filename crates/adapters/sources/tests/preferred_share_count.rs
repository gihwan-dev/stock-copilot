#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use std::time::Duration;

    use application::{Clock, DataAvailability, FinancialUnit, Fundamentals, SecretValue};
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, CommonShare, Currency, DayNumber,
        DisplayInstrumentName, InstrumentId, KoreanMasterDetail, LiquidationTrading, ListingStatus,
        MasterCode, MasterInstrument, MasterInstrumentFacts, MasterInstrumentRow,
        MasterSecurityType, MonthNumber, Nanosecond, NxtTrading, OffsetSeconds, Symbol, Timestamp,
        TradingSuspension, UnixSeconds, UntrustedText,
    };
    use sources::{
        DartCorpCode, DartCorpCodeMap, DartCorpRecord, DartFundamentalsClient, SourceEndpoint,
        SourceHttpClient, SourceWait,
    };
    use testkit::{ConnectionObservation, ConnectionProbe, serve_sequence};

    const BASE_SECONDS: i64 = 1_794_441_600;

    const HYUNDAI_SHARES: &str = r#"{
        "status": "000",
        "message": "정상",
        "list": [
            {"se": "보통주", "istc_totqy": "211,531,506", "distb_stock_co": "204,757,766"},
            {"se": "우선주", "istc_totqy": "65,202,945", "distb_stock_co": "64,885,413"},
            {"se": "합계", "istc_totqy": "276,734,451", "distb_stock_co": "269,643,179"}
        ]
    }"#;

    const COMMON_ONLY_SHARES: &str = r#"{
        "status": "000",
        "message": "정상",
        "list": [
            {"se": "보통주", "istc_totqy": "211,531,506", "distb_stock_co": "204,757,766"}
        ]
    }"#;

    struct AutoClock(AtomicU64);

    impl Clock for AutoClock {
        fn now(&self) -> Timestamp {
            let elapsed = self
                .0
                .load(Ordering::SeqCst)
                .checked_div(1_000_000_000)
                .expect("초");
            at(BASE_SECONDS.saturating_add(i64::try_from(elapsed).expect("초")))
        }
    }

    impl SourceWait for AutoClock {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let delta = u64::try_from(duration.as_nanos()).expect("나노초");
            self.0.fetch_add(delta, Ordering::SeqCst);
            Box::pin(ready(()))
        }
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(0_i32),
        )
        .expect("시각")
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn sym(code: &str) -> Symbol {
        Symbol::try_new(code).expect("종목코드")
    }

    fn kr_stock(id: &str, symbol: &str, name: &str, common_share: CommonShare) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: sym(symbol),
            instrument_id: InstrumentId::try_new(id).expect("식별자"),
            name: DisplayInstrumentName::try_new(name).expect("종목명"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: at(BASE_SECONDS),
        })
        .expect("종목")
    }

    fn hyundai_map() -> Arc<DartCorpCodeMap> {
        let master = MasterInstrumentFacts::try_new(vec![
            kr_stock("kr-hmc", "005380", "현대차", CommonShare::Common),
            kr_stock("kr-hmc-p2", "005387", "현대차2우B", CommonShare::Other),
        ])
        .expect("마스터");
        let record = DartCorpRecord {
            corp_code: DartCorpCode::try_new("00164742").expect("법인코드"),
            corp_name: UntrustedText::try_new("현대자동차").expect("법인명"),
            corp_eng_name: None,
            stock_code: Some(sym("005380")),
            modify_date: date(2026, 11, 10),
        };
        Arc::new(
            DartCorpCodeMap::from_records(vec![record], 0)
                .with_preferred_shares_from_master(&master),
        )
    }

    fn client(port: u16) -> Arc<SourceHttpClient> {
        let clock = Arc::new(AutoClock(AtomicU64::new(0)));
        let shared: Arc<dyn Clock> = Arc::<AutoClock>::clone(&clock);
        Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(port).expect("주소"),
                shared,
                clock,
                None,
            )
            .expect("클라이언트"),
        )
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("런타임")
    }

    fn json_response(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json; charset=utf-8\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn keyed(port: u16) -> DartFundamentalsClient {
        DartFundamentalsClient::new(
            client(port),
            Some(Arc::new(SecretValue::new(b"dart-key".to_vec()))),
            hyundai_map(),
        )
    }

    fn amount(text: &str) -> Amount {
        Amount::parse(&AmountInput::new(text)).expect("수량")
    }

    #[test]
    fn a_preferred_share_reads_every_share_class_of_its_parent_issuer() {
        let server = serve_sequence(vec![json_response(HYUNDAI_SHARES)]).expect("서버");
        let fundamentals = keyed(server.port());
        let DataAvailability::Available(fact) = runtime()
            .block_on(fundamentals.fetch_issuer_share_count(&sym("005387"), date(2025, 12, 31)))
            .expect("주식수")
        else {
            panic!("우선주는 발행 법인 전체 주식수를 받아야 한다");
        };
        assert_eq!(fact.value().amount(), &amount("269643179"));
        assert_eq!(fact.unit(), FinancialUnit::Count);
        let calls = server.finish().expect("요청");
        assert_eq!(calls.len(), 1_usize);
        let wire = std::str::from_utf8(&calls[0]).expect("utf8");
        assert!(wire.contains("/api/stockTotqySttus.json?"), "{wire}");
        assert!(wire.contains("corp_code=00164742"), "{wire}");
    }

    #[test]
    fn a_common_share_keeps_reading_its_own_common_share_row() {
        let server = serve_sequence(vec![json_response(HYUNDAI_SHARES)]).expect("서버");
        let fundamentals = keyed(server.port());
        let DataAvailability::Available(fact) = runtime()
            .block_on(fundamentals.fetch_issuer_share_count(&sym("005380"), date(2025, 12, 31)))
            .expect("주식수")
        else {
            panic!("보통주 주식수가 있어야 한다");
        };
        assert_eq!(fact.value().amount(), &amount("204757766"));
        let _calls = server.finish().expect("요청");
    }

    #[test]
    fn a_preferred_share_without_a_total_row_is_left_unscored_instead_of_using_common_shares() {
        let server = serve_sequence(vec![json_response(COMMON_ONLY_SHARES)]).expect("서버");
        let fundamentals = keyed(server.port());
        let shares = runtime()
            .block_on(fundamentals.fetch_issuer_share_count(&sym("005387"), date(2025, 12, 31)))
            .expect("주식수");
        assert_eq!(shares, DataAvailability::NoData);
        let _calls = server.finish().expect("요청");
    }

    #[test]
    fn the_shared_share_count_port_still_refuses_preferred_shares() {
        let probe = ConnectionProbe::bind().expect("프로브");
        let fundamentals = keyed(probe.port().expect("포트"));
        let shares = runtime()
            .block_on(fundamentals.share_count(&sym("005387"), date(2025, 12, 31)))
            .expect("주식수");
        assert_eq!(shares, DataAvailability::NoData);
        assert_eq!(
            probe.observe().expect("관측"),
            ConnectionObservation::NoConnection
        );
    }

    #[test]
    fn an_unlinked_symbol_or_missing_key_never_calls_dart() {
        let probe = ConnectionProbe::bind().expect("프로브");
        let fundamentals = keyed(probe.port().expect("포트"));
        let unlinked = runtime()
            .block_on(fundamentals.fetch_issuer_share_count(&sym("999999"), date(2025, 12, 31)))
            .expect("주식수");
        assert_eq!(unlinked, DataAvailability::NoData);
        let keyless =
            DartFundamentalsClient::new(client(probe.port().expect("포트")), None, hyundai_map());
        let unconfigured = runtime()
            .block_on(keyless.fetch_issuer_share_count(&sym("005387"), date(2025, 12, 31)))
            .expect("주식수");
        assert_eq!(unconfigured, DataAvailability::NotConfigured);
        assert_eq!(
            probe.observe().expect("관측"),
            ConnectionObservation::NoConnection
        );
    }
}
