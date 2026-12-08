#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{
        Clock, DataAvailability, DiagnosticEvent, DiagnosticsSink, Fundamentals,
        FundamentalsReading, InformationError, ParseDropReason, ParseDropSource, ParseDropStage,
        SecretValue, read_annual_fundamentals_with_diagnostics,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, CautionReason, CommonShare, Currency,
        DailyPriceFeatures, DataSource, DayNumber, DisplayInstrumentName, HardFilterCode,
        InstrumentId, KnownMarket, KoreanMasterDetail, LiquidationTrading, ListingStatus,
        MarketWarningState, MasterCode, MasterInstrument, MasterInstrumentFacts,
        MasterInstrumentRow, MasterSecurityType, MonthNumber, Nanosecond, NegativeEquityClass,
        OffsetSeconds, QuantPositionRole, QuantSectorBucket, QuantStockSources, SettledBarCount,
        Symbol, Timestamp, TradingSuspension, TrendHealth, UnixSeconds, UntrustedText,
        assemble_quant_stock_input, classify_negative_equity, evaluate_hard_filters,
        score_market_universe,
    };
    use sources::{
        ContactUserAgent, DartCorpCode, DartCorpCodeMap, DartCorpRecord, DartFundamentalsClient,
        SecCik, SecCompanyTickerRecord, SecFundamentalsClient, SecTickerCikMap, SourceEndpoint,
        SourceHttpClient, SourceWait,
    };
    use testkit::serve_sequence;

    struct AutoClock(AtomicU64);

    impl Clock for AutoClock {
        fn now(&self) -> Timestamp {
            let secs = 1_796_000_000_i64.saturating_add(
                i64::try_from(
                    self.0
                        .load(Ordering::SeqCst)
                        .checked_div(1_000_000_000_u64)
                        .expect("div"),
                )
                .expect("sec"),
            );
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
            let delta = u64::try_from(duration.as_nanos()).expect("nanos");
            self.0.fetch_add(delta, Ordering::SeqCst);
            Box::pin(std::future::ready(()))
        }
    }

    #[derive(Default)]
    struct CaptureSink {
        events: RwLock<Vec<DiagnosticEvent>>,
    }

    impl CaptureSink {
        fn parse_drops(&self) -> Vec<application::ParseDropDiagnosis> {
            self.events
                .read()
                .expect("잠금")
                .iter()
                .filter_map(|event| match event {
                    DiagnosticEvent::ParseDrop(drop) => Some(drop.clone()),
                    DiagnosticEvent::BrokerCall(_)
                    | DiagnosticEvent::ResponseRejected { .. }
                    | DiagnosticEvent::TokenIssue(_)
                    | DiagnosticEvent::Sync(_)
                    | DiagnosticEvent::AiCommandApplied { .. }
                    | DiagnosticEvent::Job(_)
                    | DiagnosticEvent::Feed(_)
                    | DiagnosticEvent::SourceCall(_)
                    | DiagnosticEvent::SourceRejected { .. }
                    | DiagnosticEvent::Relinked { .. }
                    | DiagnosticEvent::ToolRead(_)
                    | DiagnosticEvent::SettingsRewriteFailed(_)
                    | DiagnosticEvent::WakeTriggerFailed(_)
                    | DiagnosticEvent::WakeArrivalsDropped(_)
                    | DiagnosticEvent::ChatTurnFailed(_) => None,
                })
                .collect()
        }
    }

    impl DiagnosticsSink for CaptureSink {
        fn record(&self, event: &DiagnosticEvent) {
            self.events.write().expect("잠금").push(event.clone());
        }
    }

    struct DartStatementSpec<'a> {
        rev_label: &'a str,
        rev: &'a str,
        op_label: &'a str,
        op: &'a str,
        ni_label: &'a str,
        ni: &'a str,
        equity: &'a str,
    }

    struct SecFixtureSpec<'a> {
        latest_start: &'a str,
        latest_end: &'a str,
        prev_start: &'a str,
        prev_end: &'a str,
        latest_equity: i64,
        prev_equity: i64,
        treasury_tag: Option<(&'a str, i64)>,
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

    fn amt(text: &str) -> Amount {
        Amount::parse(&AmountInput::new(text)).expect("금액")
    }

    fn json_http(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn make_http(
        port: u16,
        sink: &Arc<CaptureSink>,
        user_agent: Option<ContactUserAgent>,
    ) -> Arc<SourceHttpClient> {
        let clock = Arc::new(AutoClock(AtomicU64::new(0)));
        let clock_ref: Arc<dyn Clock> = Arc::<AutoClock>::clone(&clock);
        let wait_ref: Arc<dyn SourceWait> = Arc::<AutoClock>::clone(&clock);
        let shared_sink: Arc<dyn DiagnosticsSink> = Arc::<CaptureSink>::clone(sink);
        Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(port).expect("로컬"),
                clock_ref,
                wait_ref,
                user_agent,
            )
            .expect("클라이언트")
            .with_diagnostics(shared_sink),
        )
    }

    fn dart_record(corp_code: &str, name: &str, stock_code: &str) -> DartCorpRecord {
        DartCorpRecord {
            corp_code: DartCorpCode::try_new(corp_code).expect("법인코드"),
            corp_name: UntrustedText::try_new(name).expect("기업명"),
            corp_eng_name: None,
            stock_code: Some(Symbol::try_new(stock_code).expect("심볼")),
            modify_date: date(2025, 1, 1),
        }
    }

    fn kr_master(inst_id: &str, code: &str, name: &str, common: CommonShare) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new(code).expect("심볼"),
            instrument_id: InstrumentId::try_new(inst_id).expect("식별자"),
            name: DisplayInstrumentName::try_new(name).expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share: common,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: domain::NxtTrading::Unsupported,
            }),
            observed_at: Timestamp::from_parts(
                UnixSeconds::new(1_796_000_000),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("시각"),
        })
        .expect("국내 마스터")
    }

    fn sec_ticker(cik: &str, ticker: &str, title: &str) -> SecCompanyTickerRecord {
        SecCompanyTickerRecord {
            cik: SecCik::try_new(cik).expect("CIK"),
            ticker: Symbol::try_new(ticker).expect("티커"),
            title: UntrustedText::try_new(title).expect("기업명"),
        }
    }

    fn dart_statement_json(spec: &DartStatementSpec<'_>) -> String {
        format!(
            r#"{{
                "status": "000",
                "list": [
                    {{"sj_div": "IS", "account_nm": "{}", "thstrm_amount": "{}", "currency": "KRW"}},
                    {{"sj_div": "IS", "account_nm": "{}", "thstrm_amount": "{}", "currency": "KRW"}},
                    {{"sj_div": "IS", "account_nm": "{}", "thstrm_amount": "{}", "currency": "KRW"}},
                    {{"sj_div": "BS", "account_nm": "자산총계", "thstrm_amount": "500000000000", "currency": "KRW"}},
                    {{"sj_div": "BS", "account_nm": "자본총계", "thstrm_amount": "{}", "currency": "KRW"}},
                    {{"sj_div": "BS", "account_nm": "현금및현금성자산", "thstrm_amount": "50000000000", "currency": "KRW"}},
                    {{"sj_div": "BS", "account_nm": "단기차입금", "thstrm_amount": "20000000000", "currency": "KRW"}},
                    {{"sj_div": "CF", "account_nm": "영업활동현금흐름", "thstrm_amount": "35000000000", "currency": "KRW"}},
                    {{"sj_div": "CF", "account_nm": "유형자산의 취득", "thstrm_amount": "10000000000", "currency": "KRW"}}
                ]
            }}"#,
            spec.rev_label, spec.rev, spec.op_label, spec.op, spec.ni_label, spec.ni, spec.equity,
        )
    }

    fn dart_shares_json(total_shares: &str) -> String {
        format!(
            r#"{{"status": "000", "list": [{{"se": "보통주", "istc_totqy": "{total_shares}", "tesstk_co": "0"}}]}}"#
        )
    }

    fn sec_flow_block(spec: &SecFixtureSpec<'_>, tag: &str, latest: i64, prev: i64) -> String {
        format!(
            r#""{tag}": {{"units": {{"USD": [
                {{"start": "{}", "end": "{}", "val": {latest}, "fp": "FY", "form": "10-K", "filed": "2026-02-01"}},
                {{"start": "{}", "end": "{}", "val": {prev}, "fp": "FY", "form": "10-K", "filed": "2025-02-01"}}
            ]}}}}"#,
            spec.latest_start, spec.latest_end, spec.prev_start, spec.prev_end,
        )
    }

    fn sec_instant_block(spec: &SecFixtureSpec<'_>, tag: &str, latest: i64, prev: i64) -> String {
        format!(
            r#""{tag}": {{"units": {{"USD": [
                {{"end": "{}", "val": {latest}, "fp": "FY", "form": "10-K", "filed": "2026-02-01"}},
                {{"end": "{}", "val": {prev}, "fp": "FY", "form": "10-K", "filed": "2025-02-01"}}
            ]}}}}"#,
            spec.latest_end, spec.prev_end,
        )
    }

    fn sec_companyfacts_json(spec: &SecFixtureSpec<'_>) -> String {
        let mut us_gaap = vec![
            sec_flow_block(spec, "Revenues", 26_000_000_000, 24_000_000_000),
            sec_flow_block(spec, "OperatingIncomeLoss", 11_500_000_000, 10_800_000_000),
            sec_flow_block(spec, "NetIncomeLoss", 8_200_000_000, 7_900_000_000),
            sec_instant_block(spec, "Assets", 95_000_000_000, 90_000_000_000),
            sec_instant_block(
                spec,
                "StockholdersEquity",
                spec.latest_equity,
                spec.prev_equity,
            ),
            sec_flow_block(
                spec,
                "NetCashProvidedByUsedInOperatingActivities",
                9_400_000_000,
                9_000_000_000,
            ),
            sec_flow_block(
                spec,
                "PaymentsToAcquirePropertyPlantAndEquipment",
                2_400_000_000,
                2_200_000_000,
            ),
            sec_instant_block(
                spec,
                "CashAndCashEquivalentsAtCarryingValue",
                3_200_000_000,
                3_000_000_000,
            ),
            sec_instant_block(spec, "LongTermDebt", 38_000_000_000, 36_000_000_000),
        ];
        if let Some((tag, val)) = spec.treasury_tag {
            us_gaap.push(sec_instant_block(spec, tag, val, val));
        }
        format!(
            r#"{{"facts":{{"us-gaap":{{{}}},"dei":{{"EntityCommonStockSharesOutstanding":{{"units":{{"shares":[
                {{"end":"{}","val":715000000,"fp":"FY","form":"10-K","filed":"2026-02-01"}},
                {{"end":"{}","val":720000000,"fp":"FY","form":"10-K","filed":"2025-02-01"}}
            ]}}}}}}}}}}"#,
            us_gaap.join(","),
            spec.latest_end,
            spec.prev_end,
        )
    }

    fn assert_available<T>(reading: &DataAvailability<T>) {
        match reading {
            DataAvailability::Available(_) => {}
            DataAvailability::NoData | DataAvailability::NotConfigured => {
                panic!("Available 응답 기대");
            }
        }
    }

    fn assert_invalid_response(error: &InformationError) {
        match error {
            InformationError::InvalidResponse(_) => {}
            InformationError::Unavailable(_) | InformationError::InvalidCredential(_) => {
                panic!("InvalidResponse 기대");
            }
        }
    }

    fn dart_drop_fixtures() -> Vec<Vec<u8>> {
        vec![
            json_http(r#"{"status":"013","message":"조회된 데이타가 없습니다."}"#),
            json_http(r#"{"status":"000","list":[]}"#),
            json_http(
                r#"{"status":"000","list":[
                    {"sj_div":"BS","account_nm":"기타자산","thstrm_amount":"500","currency":"KRW"},
                    {"sj_div":"IS","account_nm":"매출액","thstrm_amount":"1000","currency":"JPY"}
                ]}"#,
            ),
            json_http(
                r#"{"status":"000","list":[
                    {"sj_div":"IS","account_nm":"매출액","thstrm_amount":"NOT_A_NUMBER","currency":"KRW"}
                ]}"#,
            ),
        ]
    }

    #[test]
    fn dart_no_data_emits_zero_parse_drops_while_dropped_rows_and_unmapped_core_emit_diagnostics() {
        let server = serve_sequence(dart_drop_fixtures()).expect("서버");
        let sink = Arc::new(CaptureSink::default());
        let client = DartFundamentalsClient::new(
            make_http(server.port(), &sink, None),
            Some(Arc::new(SecretValue::new(b"dart-key".to_vec()))),
            Arc::new(DartCorpCodeMap::from_records(
                vec![dart_record("00126380", "삼성전자", "005930")],
                0,
            )),
        );
        let symbol = Symbol::try_new("005930").expect("심볼");
        runtime().block_on(async {
            let no_data = client
                .statements(&symbol, date(2025, 12, 31))
                .await
                .expect("정상 NoData");
            assert_eq!(no_data, DataAvailability::NoData);
            assert_eq!(sink.parse_drops().len(), 0_usize);

            let partial = client
                .statements(&symbol, date(2024, 12, 31))
                .await
                .expect("부분 파싱");
            assert_available(&partial);
            let drops = sink.parse_drops();
            assert!(drops.iter().any(|drop| {
                drop.source == ParseDropSource::from_data_source(DataSource::DartFundamentals)
                    && drop.stage == ParseDropStage::DartFundamentals
                    && drop.reason == ParseDropReason::CurrencyOrPeriodMismatch
                    && *drop.dropped.as_u32() == 1_u32
                    && *drop.kept.as_u32() == 1_u32
            }));
            assert!(drops.iter().any(|drop| {
                drop.stage == ParseDropStage::DartFundamentals
                    && drop.reason == ParseDropReason::UnmappedAccountLabel
            }));

            let err = client
                .statements(&symbol, date(2023, 12, 31))
                .await
                .expect_err("금액 파싱 실패");
            assert_invalid_response(&err);
            assert!(sink.parse_drops().iter().any(|drop| {
                drop.stage == ParseDropStage::DartFundamentals
                    && drop.reason == ParseDropReason::UnparseableAmount
            }));
        });
        let _calls = server.finish().expect("서버 종료");
    }

    #[test]
    fn sec_empty_facts_emit_zero_parse_drops_while_malformed_and_incomplete_records_emit_diagnostics()
     {
        let server = serve_sequence(vec![
            json_http(r#"{"facts":{}}"#),
            json_http(
                r#"{"facts":{"us-gaap":{"Revenues":{"units":{"USD":[
                    {"start":"2024-01-01","end":"2024-12-31","val":1000000000,"fp":"FY","form":"10-K","filed":"2025-02-01"},
                    {"start":"2023-01-01","end":"not-a-date","val":900000000,"fp":"FY","form":"10-K","filed":"2024-02-01"}
                ]}}}}}"#,
            ),
        ])
        .expect("서버");
        let sink = Arc::new(CaptureSink::default());
        let ticker_map = Arc::new(SecTickerCikMap::from_records(vec![
            sec_ticker("0000320193", "AAPL", "Apple Inc."),
            sec_ticker("0001045810", "NVDA", "NVIDIA Corp"),
        ]));
        let client = SecFundamentalsClient::new(make_http(
            server.port(),
            &sink,
            Some(ContactUserAgent::try_new("stock-copilot test@example.com").expect("UA")),
        ))
        .with_ticker_map(ticker_map);
        runtime().block_on(async {
            let no_data = client
                .statements(&Symbol::try_new("AAPL").expect("심볼"), date(2024, 12, 31))
                .await
                .expect("빈 facts");
            assert_eq!(no_data, DataAvailability::NoData);
            assert_eq!(sink.parse_drops().len(), 0_usize);

            let partial = client
                .statements(&Symbol::try_new("NVDA").expect("심볼"), date(2024, 12, 31))
                .await
                .expect("불완전 facts");
            assert_eq!(partial, DataAvailability::NoData);
            let drops = sink.parse_drops();
            assert!(drops.iter().any(|drop| {
                drop.source == ParseDropSource::from_data_source(DataSource::SecEdgar)
                    && drop.stage == ParseDropStage::SecFundamentals
                    && drop.reason == ParseDropReason::InvalidRowTimestamp
            }));
            assert!(drops.iter().any(|drop| {
                drop.stage == ParseDropStage::SecFundamentals
                    && drop.reason == ParseDropReason::MissingRequiredField
            }));
            assert!(
                !drops
                    .iter()
                    .any(|drop| { drop.reason == ParseDropReason::UnmappedAccountLabel })
            );
        });
        let _calls = server.finish().expect("서버 종료");
    }

    #[test]
    fn sec_ignores_incomplete_historical_years_and_counts_missing_end_date_without_duplicate_unmapped()
     {
        let mut with_old_incomplete = sec_companyfacts_json(&SecFixtureSpec {
            latest_start: "2024-09-29",
            latest_end: "2025-09-27",
            prev_start: "2023-10-01",
            prev_end: "2024-09-28",
            latest_equity: 62_000_000_000,
            prev_equity: 56_000_000_000,
            treasury_tag: None,
        });
        with_old_incomplete = with_old_incomplete.replacen(
            r#""Revenues": {"units": {"USD": ["#,
            r#""Revenues": {"units": {"USD": [{"start":"2015-09-27","end":"2016-09-24","val":20000000000,"fp":"FY","form":"10-K","filed":"2016-11-01"},"#,
            1,
        );
        let missing_end_only = r#"{"facts":{"us-gaap":{"Revenues":{"units":{"USD":[
            {"val":1000000000,"fp":"FY","form":"10-K","filed":"2025-02-01"}
        ]}}}}}"#;
        let server = serve_sequence(vec![
            json_http(&with_old_incomplete),
            json_http(missing_end_only),
        ])
        .expect("서버");
        let sink = Arc::new(CaptureSink::default());
        let ticker_map = Arc::new(SecTickerCikMap::from_records(vec![
            sec_ticker("0000320193", "AAPL", "Apple Inc."),
            sec_ticker("0000789019", "MSFT", "Microsoft Corp"),
        ]));
        let client = SecFundamentalsClient::new(make_http(
            server.port(),
            &sink,
            Some(ContactUserAgent::try_new("stock-copilot test@example.com").expect("UA")),
        ))
        .with_ticker_map(ticker_map);
        runtime().block_on(async {
            let aapl = client
                .statements(&Symbol::try_new("AAPL").expect("심볼"), date(2025, 12, 31))
                .await
                .expect("과거 구연도 누락 정상 수집");
            assert_available(&aapl);
            assert_eq!(sink.parse_drops().len(), 0_usize);

            let msft = client
                .statements(&Symbol::try_new("MSFT").expect("심볼"), date(2025, 12, 31))
                .await
                .expect("end 누락");
            assert_eq!(msft, DataAvailability::NoData);
            let drops = sink.parse_drops();
            assert_eq!(drops.len(), 1_usize);
            assert_eq!(
                drops[0].source,
                ParseDropSource::from_data_source(DataSource::SecEdgar)
            );
            assert_eq!(drops[0].reason, ParseDropReason::InvalidRowTimestamp);
            assert_eq!(*drops[0].dropped.as_u32(), 1_u32);
        });
        let _calls = server.finish().expect("서버 종료");
    }

    fn corpus1_statement_specs() -> [DartStatementSpec<'static>; 6] {
        [
            DartStatementSpec {
                rev_label: "매출액",
                rev: "300000000000",
                op_label: "영업이익",
                op: "42000000000",
                ni_label: "당기순이익",
                ni: "33000000000",
                equity: "200000000000",
            },
            DartStatementSpec {
                rev_label: "매출액",
                rev: "260000000000",
                op_label: "영업이익",
                op: "34000000000",
                ni_label: "당기순이익",
                ni: "27000000000",
                equity: "180000000000",
            },
            DartStatementSpec {
                rev_label: "매출액",
                rev: "120000000000",
                op_label: "연결영업손실",
                op: "18000000000",
                ni_label: "당기순손실",
                ni: "14000000000",
                equity: "90000000000",
            },
            DartStatementSpec {
                rev_label: "매출액",
                rev: "130000000000",
                op_label: "영업손실",
                op: "9000000000",
                ni_label: "당기순손실",
                ni: "7000000000",
                equity: "105000000000",
            },
            DartStatementSpec {
                rev_label: "영업수익",
                rev: "450000000000",
                op_label: "연결영업이익(손실)",
                op: "80000000000",
                ni_label: "지배기업소유주지분당기순이익",
                ni: "62000000000",
                equity: "520000000000",
            },
            DartStatementSpec {
                rev_label: "순영업수익",
                rev: "410000000000",
                op_label: "영업손익",
                op: "72000000000",
                ni_label: "당기순손익",
                ni: "56000000000",
                equity: "490000000000",
            },
        ]
    }

    fn corpus1_responses() -> Vec<Vec<u8>> {
        let specs = corpus1_statement_specs();
        let bodies: Vec<String> = specs.iter().map(dart_statement_json).collect();
        let shares = dart_shares_json("10000000");
        vec![
            json_http(&bodies[0]),
            json_http(&bodies[1]),
            json_http(&shares),
            json_http(&bodies[2]),
            json_http(&bodies[3]),
            json_http(&shares),
            json_http(&bodies[4]),
            json_http(&bodies[5]),
            json_http(&shares),
            json_http(&bodies[0]),
        ]
    }

    fn corpus1_corp_map() -> Arc<DartCorpCodeMap> {
        let master = MasterInstrumentFacts::try_new(vec![
            kr_master("KR7005380001", "005380", "현대차", CommonShare::Common),
            kr_master("KR7005382007", "005387", "현대차2우B", CommonShare::Other),
        ])
        .expect("마스터");
        Arc::new(
            DartCorpCodeMap::from_records(
                vec![
                    dart_record("00100001", "흑자제조", "005930"),
                    dart_record("00100002", "적자제조", "035720"),
                    dart_record("00100003", "금융지주", "105560"),
                    dart_record("00164742", "현대자동차", "005380"),
                ],
                0,
            )
            .with_preferred_shares_from_master(&master),
        )
    }

    async fn read_ready<F: Fundamentals>(
        client: &F,
        code: &str,
        now: Timestamp,
        sink: &CaptureSink,
    ) -> Box<application::AnnualFundamentals> {
        let symbol = Symbol::try_new(code).expect("심볼");
        match read_annual_fundamentals_with_diagnostics(client, &symbol, now, Some(sink)).await {
            FundamentalsReading::Ready(data) => data,
            FundamentalsReading::NoData
            | FundamentalsReading::NotConfigured
            | FundamentalsReading::Unavailable => panic!("{code} Ready 기대"),
        }
    }

    #[test]
    fn corpus1_dart_adapter_variants_penetrate_to_domain_quant_inputs() {
        let server = serve_sequence(corpus1_responses()).expect("서버");
        let sink = Arc::new(CaptureSink::default());
        let client = DartFundamentalsClient::new(
            make_http(server.port(), &sink, None),
            Some(Arc::new(SecretValue::new(b"dart-key".to_vec()))),
            corpus1_corp_map(),
        );
        let now = Timestamp::from_parts(
            UnixSeconds::new(1_796_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(9 * 3600),
        )
        .expect("시각");
        runtime().block_on(async {
            let mfg = read_ready(&client, "005930", now, sink.as_ref()).await;
            assert!(mfg.latest.operating_income.as_decimal().is_sign_positive());

            let loss = read_ready(&client, "035720", now, sink.as_ref()).await;
            assert!(loss.latest.operating_income.as_decimal().is_sign_negative());
            assert!(loss.latest.net_income.as_decimal().is_sign_negative());

            let fin = read_ready(&client, "105560", now, sink.as_ref()).await;
            assert_eq!(fin.latest.revenue, amt("450000000000"));
            assert_eq!(fin.currency, Currency::Krw);

            let pref = client
                .statements(
                    &Symbol::try_new("005387").expect("우선주"),
                    date(2025, 12, 31),
                )
                .await
                .expect("우선주 본주 재무");
            assert_available(&pref);
            assert_eq!(sink.parse_drops().len(), 0_usize);
        });
        let _calls = server.finish().expect("서버 종료");
    }

    fn corpus2_responses() -> Vec<Vec<u8>> {
        let aapl = sec_companyfacts_json(&SecFixtureSpec {
            latest_start: "2024-09-29",
            latest_end: "2025-09-27",
            prev_start: "2023-10-01",
            prev_end: "2024-09-28",
            latest_equity: 62_000_000_000,
            prev_equity: 56_000_000_000,
            treasury_tag: None,
        });
        let nvda = sec_companyfacts_json(&SecFixtureSpec {
            latest_start: "2024-01-29",
            latest_end: "2025-01-26",
            prev_start: "2023-01-30",
            prev_end: "2024-01-28",
            latest_equity: 43_000_000_000,
            prev_equity: 32_000_000_000,
            treasury_tag: None,
        });
        let mcd = sec_companyfacts_json(&SecFixtureSpec {
            latest_start: "2025-01-01",
            latest_end: "2025-12-31",
            prev_start: "2024-01-01",
            prev_end: "2024-12-31",
            latest_equity: -4_800_000_000,
            prev_equity: -4_500_000_000,
            treasury_tag: Some(("TreasuryStockValue", 75_000_000_000)),
        });
        let dstr = sec_companyfacts_json(&SecFixtureSpec {
            latest_start: "2025-01-01",
            latest_end: "2025-12-31",
            prev_start: "2024-01-01",
            prev_end: "2024-12-31",
            latest_equity: -2_500_000_000,
            prev_equity: -1_800_000_000,
            treasury_tag: None,
        });
        vec![
            json_http(&aapl),
            json_http(&nvda),
            json_http(&mcd),
            json_http(&dstr),
        ]
    }

    fn us_quant_input(
        code: &str,
        role: QuantPositionRole,
        data: &application::AnnualFundamentals,
    ) -> domain::QuantStockInput {
        let prices = DailyPriceFeatures {
            settled_bars: SettledBarCount::new(260_usize),
            close_price: amt("290"),
            average_turnover_20d: amt("500000000"),
            return_20d_pct: amt("0.04"),
            momentum_risk_adj: amt("0.8"),
            near_52w_high_ratio: amt("0.94"),
            volume_flow_20d: amt("0.1"),
            trend: TrendHealth::Intact,
        };
        let mut input = assemble_quant_stock_input(&QuantStockSources {
            symbol: Symbol::try_new(code).expect("티커"),
            market: KnownMarket::Us,
            role,
            sector: QuantSectorBucket::ConsumerDiscretionary,
            warning: MarketWarningState::Clear,
            prices,
            shares_outstanding: data.shares_outstanding,
            latest_year: data.latest,
            previous_year: data.previous,
        });
        input.treasury_stock_abs = data.treasury_stock_abs;
        input
    }

    fn assert_corpus2_negative_equity_scores(
        aapl_input: domain::QuantStockInput,
        nvda_input: domain::QuantStockInput,
        mcd_input: domain::QuantStockInput,
        dstr_input: domain::QuantStockInput,
    ) {
        assert!(mcd_input.equity.as_decimal().is_sign_negative());
        assert_eq!(
            classify_negative_equity(&mcd_input),
            NegativeEquityClass::BuybackQuality
        );
        assert_eq!(evaluate_hard_filters(&mcd_input).len(), 0_usize);
        assert_eq!(
            classify_negative_equity(&dstr_input),
            NegativeEquityClass::DistressedNegative
        );
        assert!(evaluate_hard_filters(&dstr_input).contains(&HardFilterCode::H3FinancialDistress));
        let scored = score_market_universe(&[
            aapl_input.clone(),
            nvda_input.clone(),
            mcd_input.clone(),
            dstr_input.clone(),
        ]);
        assert_eq!(scored.len(), 4_usize);
        let mcd_row = scored
            .iter()
            .find(|row| row.symbol == Symbol::try_new("MCD").expect("심볼"))
            .expect("MCD 점수");
        assert!(mcd_row.quality_score.as_decimal() > Amount::ZERO.as_decimal());
        assert!(mcd_row.value_score.as_decimal() > Amount::ZERO.as_decimal());
        assert!(mcd_row.total_score.as_decimal() > Amount::ZERO.as_decimal());
        assert!(
            !mcd_row
                .cautions
                .contains(&CautionReason::HardFilterDisqualified(
                    HardFilterCode::H3FinancialDistress,
                ))
        );

        let mut deeper_neg_mcd = mcd_input;
        deeper_neg_mcd.equity = amt("-12000000000");
        let rescored = score_market_universe(&[aapl_input, nvda_input, deeper_neg_mcd, dstr_input]);
        let mcd_deeper_row = rescored
            .iter()
            .find(|row| row.symbol == Symbol::try_new("MCD").expect("심볼"))
            .expect("MCD 재채점");
        assert_eq!(mcd_deeper_row.value_score, mcd_row.value_score);

        let dstr_row = scored
            .iter()
            .find(|row| row.symbol == Symbol::try_new("DSTR").expect("심볼"))
            .expect("DSTR 점수");
        assert!(
            dstr_row
                .cautions
                .contains(&CautionReason::HardFilterDisqualified(
                    HardFilterCode::H3FinancialDistress,
                ))
        );
        assert!(dstr_row.quality_score.as_decimal() < mcd_row.quality_score.as_decimal());
        assert!(dstr_row.total_score.as_decimal() < mcd_row.total_score.as_decimal());
    }

    #[test]
    fn corpus2_sec_non_december_fy_and_negative_equity_variants_penetrate_to_domain_scoring() {
        let server = serve_sequence(corpus2_responses()).expect("서버");
        let sink = Arc::new(CaptureSink::default());
        let ticker_map = Arc::new(SecTickerCikMap::from_records(vec![
            sec_ticker("0000320193", "AAPL", "Apple Inc."),
            sec_ticker("0001045810", "NVDA", "NVIDIA Corp"),
            sec_ticker("0000063908", "MCD", "McDonald's Corp"),
            sec_ticker("0000999999", "DSTR", "Distressed Corp"),
        ]));
        let client = SecFundamentalsClient::new(make_http(
            server.port(),
            &sink,
            Some(ContactUserAgent::try_new("stock-copilot test@example.com").expect("UA")),
        ))
        .with_ticker_map(ticker_map);
        let now = Timestamp::from_parts(
            UnixSeconds::new(1_796_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각");
        runtime().block_on(async {
            let aapl_data = read_ready(&client, "AAPL", now, sink.as_ref()).await;
            assert_eq!(aapl_data.currency, Currency::Usd);
            let aapl_input = us_quant_input("AAPL", QuantPositionRole::Candidate, &aapl_data);

            let nvda_data = read_ready(&client, "NVDA", now, sink.as_ref()).await;
            assert_eq!(nvda_data.currency, Currency::Usd);
            let nvda_input = us_quant_input("NVDA", QuantPositionRole::Candidate, &nvda_data);

            let mcd_data = read_ready(&client, "MCD", now, sink.as_ref()).await;
            assert_eq!(mcd_data.treasury_stock_abs, Some(amt("75000000000")));
            let mcd_input = us_quant_input("MCD", QuantPositionRole::Candidate, &mcd_data);

            let dstr_data = read_ready(&client, "DSTR", now, sink.as_ref()).await;
            let mut dstr_input = us_quant_input("DSTR", QuantPositionRole::Held, &dstr_data);
            dstr_input.ebit_ttm = amt("-500000000");
            dstr_input.net_income_ttm = amt("-1200000000");

            assert_corpus2_negative_equity_scores(aapl_input, nvda_input, mcd_input, dstr_input);
            assert_eq!(sink.parse_drops().len(), 0_usize);
        });
        let _calls = server.finish().expect("서버 종료");
    }
}
