#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use std::time::Duration;

    use application::{Clock, DataAvailability, FeedCursor, Fundamentals, NewsFeed, SecretValue};
    use domain::{
        CalendarDate, CalendarYear, CommonShare, Currency, DayNumber, DisplayInstrumentName,
        InstrumentId, KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode,
        MasterInstrument, MasterInstrumentFacts, MasterInstrumentRow, MasterSecurityType,
        MonthNumber, Nanosecond, NormalizedUrl, NxtTrading, OffsetSeconds, Symbol, Timestamp,
        TradingSuspension, UnixSeconds, UntrustedText, korean_preferred_parent_map,
        preferred_issuer_stems, resolve_korean_parent_common_share,
    };
    use sources::{
        CorpCodeResolution, CorpMapFuture, CorpNameCodeResolver, DartCorpCode, DartCorpCodeMap,
        DartCorpMapSource, DartCorpRecord, DartFundamentalsClient, DartKeySource, DartLatestFeed,
        KindMarket, MatchDictionaryEntry, MatchNameAmbiguity, MatchNameKind, NewsLinkHints,
        SecretFuture, SourceEndpoint, SourceHttpClient, SourceWait, StockMatcher,
    };
    use testkit::{ConnectionObservation, ConnectionProbe, serve_sequence};

    const BASE_SECONDS: i64 = 1_794_441_600;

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

    #[derive(Clone, Copy)]
    struct StockSpec<'a> {
        id: &'a str,
        symbol: &'a str,
        name: &'a str,
        common_share: CommonShare,
        security_type: &'a str,
        listing_status: ListingStatus,
    }

    fn kr_stock(spec: StockSpec<'_>) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: sym(spec.symbol),
            instrument_id: InstrumentId::try_new(spec.id).expect("식별자"),
            name: DisplayInstrumentName::try_new(spec.name).expect("종목명"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new(spec.security_type).expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: spec.listing_status,
            common_share: spec.common_share,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: at(BASE_SECONDS),
        })
        .expect("종목")
    }

    fn kr_common(id: &str, symbol: &str, name: &str) -> MasterInstrument {
        kr_stock(StockSpec {
            id,
            symbol,
            name,
            common_share: CommonShare::Common,
            security_type: "STOCK",
            listing_status: ListingStatus::Active,
        })
    }

    fn kr_preferred(id: &str, symbol: &str, name: &str) -> MasterInstrument {
        kr_stock(StockSpec {
            id,
            symbol,
            name,
            common_share: CommonShare::Other,
            security_type: "STOCK",
            listing_status: ListingStatus::Active,
        })
    }

    fn us_non_common(id: &str, symbol: &str, name: &str) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("NYSE").expect("시장"),
            symbol: sym(symbol),
            instrument_id: InstrumentId::try_new(id).expect("식별자"),
            name: DisplayInstrumentName::try_new(name).expect("종목명"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Usd,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Other,
            korean_detail: None,
            observed_at: at(BASE_SECONDS),
        })
        .expect("미국종목")
    }

    fn hyundai_record() -> DartCorpRecord {
        DartCorpRecord {
            corp_code: DartCorpCode::try_new("00164742").expect("법인코드"),
            corp_name: UntrustedText::try_new("현대자동차").expect("법인명"),
            corp_eng_name: Some(UntrustedText::try_new("Hyundai Motor").expect("영문명")),
            stock_code: Some(sym("005380")),
            modify_date: date(2026, 11, 10),
        }
    }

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

    struct StaticKey(&'static str);

    impl DartKeySource for StaticKey {
        fn dart_key(&self) -> SecretFuture<'_> {
            Box::pin(ready(Some(SecretValue::new(self.0.as_bytes().to_vec()))))
        }
    }

    fn stems(name: &str) -> Vec<String> {
        let display = DisplayInstrumentName::try_new(name).expect("종목명");
        preferred_issuer_stems(&display)
            .into_iter()
            .map(|stem| stem.as_str().to_owned())
            .collect()
    }

    #[test]
    fn preferred_share_suffix_patterns_resolve_korean_parent_common_shares() {
        assert_eq!(stems("현대차2우B"), vec!["현대차2", "현대차"]);
        assert_eq!(stems("CJ4우(전환)"), vec!["cj4", "cj"]);
        assert_eq!(stems("CJ제일제당 우"), vec!["cj제일제당"]);
        assert_eq!(stems("가우"), Vec::<String>::new());
        assert_eq!(stems("현대차B"), Vec::<String>::new());

        let instruments = vec![
            kr_common("kr-hmc", "005380", "현대차"),
            kr_preferred("kr-hmc-p1", "005385", "현대차우"),
            kr_preferred("kr-hmc-p2", "005387", "현대차2우B"),
            kr_common("kr-sec", "005930", "삼성전자"),
            kr_preferred("kr-sec-p", "005935", "삼성전자우"),
            kr_common("kr-lgc", "051910", "LG화학"),
            kr_preferred("kr-lgc-p", "051915", "LG화학우"),
            kr_common("kr-cj", "001040", "CJ"),
            kr_preferred("kr-cj-p4", "00104K", "CJ4우(전환)"),
            kr_common("kr-sk", "034730", "SK"),
            kr_preferred("kr-sk-p", "03473K", "SK우"),
        ];
        let map = korean_preferred_parent_map(&instruments);
        assert_eq!(map.get(&sym("005385")), Some(&sym("005380")));
        assert_eq!(map.get(&sym("005387")), Some(&sym("005380")));
        assert_eq!(map.get(&sym("005935")), Some(&sym("005930")));
        assert_eq!(map.get(&sym("051915")), Some(&sym("051910")));
        assert_eq!(map.get(&sym("00104K")), Some(&sym("001040")));
        assert_eq!(map.get(&sym("03473K")), Some(&sym("034730")));
        assert_eq!(map.get(&sym("005380")), None);
    }

    #[test]
    fn ambiguous_short_conflicting_non_stock_delisted_and_us_instruments_are_rejected() {
        let short_unrelated = kr_preferred("kr-short-bad", "999995", "SK우");
        let short_one_char = kr_preferred("kr-one-char", "123455", "가우");
        let duplicate_pref = kr_preferred("kr-dup-p", "888885", "중복사우");
        let conflicting_prefix = kr_preferred("kr-conflict", "777775", "다른회사우");
        let etf_other = kr_stock(StockSpec {
            id: "kr-etf",
            symbol: "005389",
            name: "현대차우",
            common_share: CommonShare::Other,
            security_type: "ETF",
            listing_status: ListingStatus::Active,
        });
        let delisted_pref = kr_preferred("kr-delist-p", "666665", "폐지사우");
        let us_pref = us_non_common("us-brk", "BRKB", "버크셔우");
        let instruments = vec![
            kr_common("kr-sk", "034730", "SK"),
            kr_common("kr-one", "123450", "가"),
            kr_common("kr-dup-1", "111110", "중복사"),
            kr_common("kr-dup-2", "222220", "중복사"),
            kr_common("kr-owner", "777770", "본래회사"),
            kr_common("kr-other", "555550", "다른회사"),
            kr_common("kr-hmc", "005380", "현대차"),
            kr_stock(StockSpec {
                id: "kr-delist",
                symbol: "666660",
                name: "폐지사",
                common_share: CommonShare::Common,
                security_type: "STOCK",
                listing_status: ListingStatus::Delisted,
            }),
            short_unrelated.clone(),
            short_one_char.clone(),
            duplicate_pref.clone(),
            conflicting_prefix.clone(),
            etf_other.clone(),
            delisted_pref.clone(),
            us_pref.clone(),
        ];
        for rejected in [
            &short_unrelated,
            &short_one_char,
            &duplicate_pref,
            &conflicting_prefix,
            &etf_other,
            &delisted_pref,
            &us_pref,
        ] {
            assert_eq!(
                resolve_korean_parent_common_share(rejected, &instruments),
                None
            );
        }
    }

    #[test]
    fn dart_corp_map_links_preferred_shares_for_disclosures_and_statements_but_not_share_count() {
        let master = MasterInstrumentFacts::try_new(vec![
            kr_common("kr-hmc", "005380", "현대차"),
            kr_preferred("kr-hmc-p2", "005387", "현대차2우B"),
        ])
        .expect("마스터");
        let mut corp_map = DartCorpCodeMap::from_records(vec![hyundai_record()], 0)
            .with_preferred_shares_from_master(&master);
        let expected_code = DartCorpCode::try_new("00164742").expect("법인코드");
        assert_eq!(
            corp_map.corp_code_for_symbol(&sym("005380")),
            Some(&expected_code)
        );
        assert_eq!(
            corp_map.corp_code_for_symbol(&sym("005387")),
            Some(&expected_code)
        );
        assert_eq!(
            corp_map.direct_corp_code_for_symbol(&sym("005380")),
            Some(&expected_code)
        );
        assert_eq!(corp_map.direct_corp_code_for_symbol(&sym("005387")), None);
        assert_eq!(
            corp_map.preferred_symbols_for_corp_code(&expected_code),
            vec![sym("005387")]
        );
        corp_map.merge_updates(vec![hyundai_record()]);
        assert_eq!(
            corp_map.corp_code_for_symbol(&sym("005387")),
            Some(&expected_code)
        );
        let reconciled = corp_map.reconcile_with_master(&master);
        assert_eq!(reconciled.matched.len(), 2);
        assert_eq!(reconciled.unmatched.len(), 0);

        let resolver = CorpNameCodeResolver::from_master(&master, Some(&corp_map));
        match resolver.resolve("현대자동차", KindMarket::Kospi) {
            CorpCodeResolution::Matched(candidate) => assert_eq!(candidate.symbol, sym("005380")),
            CorpCodeResolution::Unmatched | CorpCodeResolution::Ambiguous(_) => {
                panic!("현대자동차 본주 단일 매칭이어야 한다");
            }
        }

        let probe = ConnectionProbe::bind().expect("프로브");
        let fundamentals = DartFundamentalsClient::new(
            client(probe.port().expect("포트")),
            Some(Arc::new(SecretValue::new(b"dart-key".to_vec()))),
            Arc::new(corp_map),
        );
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
    fn dart_fundamentals_fetches_issuer_statements_and_dart_feed_hints_preferred_shares() {
        let master = MasterInstrumentFacts::try_new(vec![
            kr_common("kr-hmc", "005380", "현대차"),
            kr_preferred("kr-hmc-p2", "005387", "현대차2우B"),
        ])
        .expect("마스터");
        let corp_map = Arc::new(
            DartCorpCodeMap::from_records(vec![hyundai_record()], 0)
                .with_preferred_shares_from_master(&master),
        );
        let stmt_body = r#"{"status":"000","list":[{"sj_div":"IS","account_nm":"매출액","thstrm_amount":"162,663,500,000,000","currency":"KRW"}]}"#;
        let stmt_server = serve_sequence(vec![json_response(stmt_body)]).expect("재무서버");
        let fundamentals = DartFundamentalsClient::new(
            client(stmt_server.port()),
            Some(Arc::new(SecretValue::new(b"dart-key".to_vec()))),
            Arc::clone(&corp_map),
        );
        let stmts = runtime()
            .block_on(fundamentals.statements(&sym("005387"), date(2025, 12, 31)))
            .expect("재무");
        match stmts {
            DataAvailability::Available(rows) => assert_eq!(rows.len(), 1),
            DataAvailability::NoData | DataAvailability::NotConfigured => {
                panic!("재무제표가 있어야 한다");
            }
        }
        let stmt_requests = stmt_server.finish().expect("요청");
        assert!(String::from_utf8_lossy(&stmt_requests[0]).contains("corp_code=00164742"));

        let dart_list = r#"{"status":"000","page_no":1,"total_page":1,"total_count":1,"list":[{"corp_cls":"Y","corp_name":"현대자동차","corp_code":"00164742","stock_code":"005380","report_nm":"주요사항보고서","rcept_no":"20261112000011","flr_nm":"현대자동차","rcept_dt":"20261112","rm":""}]}"#;
        let feed_server = serve_sequence(vec![json_response(dart_list)]).expect("공시서버");
        let hints = NewsLinkHints::default();
        let feed = DartLatestFeed::new(
            client(feed_server.port()),
            Arc::new(StaticKey("0123456789abcdef0123456789abcdef01234567")),
            hints.clone(),
        )
        .with_corp_map(corp_map);
        let found = runtime()
            .block_on(feed.new_items(FeedCursor::Start))
            .expect("수집");
        match found {
            DataAvailability::Available((items, _cursor)) => assert_eq!(items.len(), 1),
            DataAvailability::NoData | DataAvailability::NotConfigured => {
                panic!("공시가 있어야 한다");
            }
        }
        let url =
            NormalizedUrl::try_new("https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261112000011")
                .expect("주소");
        let linked: Vec<String> = hints
            .take(&url)
            .into_iter()
            .map(|id| id.as_str().to_owned())
            .collect();
        assert_eq!(linked, vec![String::from("005380"), String::from("005387")]);
        let _captured = feed_server.finish().expect("요청");
    }

    #[test]
    fn stock_matcher_links_both_common_and_preferred_shares_for_shared_issuer_name() {
        let matcher = StockMatcher::new(vec![
            MatchDictionaryEntry::new(
                InstrumentId::try_new("005380").expect("본주"),
                "현대차",
                MatchNameKind::Official,
                MatchNameAmbiguity::Distinct,
            )
            .expect("항목"),
            MatchDictionaryEntry::new(
                InstrumentId::try_new("005387").expect("우선주"),
                "현대차",
                MatchNameKind::Alias,
                MatchNameAmbiguity::Distinct,
            )
            .expect("항목"),
            MatchDictionaryEntry::new(
                InstrumentId::try_new("011070").expect("이노텍"),
                "LG이노텍",
                MatchNameKind::Official,
                MatchNameAmbiguity::Distinct,
            )
            .expect("항목"),
            MatchDictionaryEntry::new(
                InstrumentId::try_new("003550").expect("지주"),
                "LG",
                MatchNameKind::Official,
                MatchNameAmbiguity::Distinct,
            )
            .expect("항목"),
        ]);
        let both = matcher
            .match_title(&UntrustedText::try_new("현대차, 3분기 영업이익 급증").expect("제목"));
        let both_ids: Vec<&str> = both.matched().iter().map(InstrumentId::as_str).collect();
        assert_eq!(both_ids, vec!["005380", "005387"]);
        let longer = matcher
            .match_title(&UntrustedText::try_new("LG이노텍 카메라 모듈 공급").expect("제목"));
        let longer_ids: Vec<&str> = longer.matched().iter().map(InstrumentId::as_str).collect();
        assert_eq!(longer_ids, vec!["011070"]);
    }

    struct DynamicCorpMap(Arc<DartCorpCodeMap>);

    impl DartCorpMapSource for DynamicCorpMap {
        fn corp_map(&self) -> CorpMapFuture<'_> {
            let map = Arc::clone(&self.0);
            Box::pin(ready(Some(map)))
        }
    }

    #[test]
    fn dart_latest_feed_links_preferred_share_via_dynamic_corp_map_source() {
        let master = MasterInstrumentFacts::try_new(vec![
            kr_common("kr-hmc", "005380", "현대차"),
            kr_preferred("kr-hmc-p2", "005387", "현대차2우B"),
        ])
        .expect("마스터");
        let corp_map = Arc::new(
            DartCorpCodeMap::from_records(vec![hyundai_record()], 0)
                .with_preferred_shares_from_master(&master),
        );
        let dart_list = r#"{"status":"000","page_no":1,"total_page":1,"total_count":1,"list":[{"corp_cls":"Y","corp_name":"현대자동차","corp_code":"00164742","stock_code":"005380","report_nm":"주요사항보고서","rcept_no":"20261112000019","flr_nm":"현대자동차","rcept_dt":"20261112","rm":""}]}"#;
        let feed_server = serve_sequence(vec![json_response(dart_list)]).expect("공시서버");
        let hints = NewsLinkHints::default();
        let feed = DartLatestFeed::new(
            client(feed_server.port()),
            Arc::new(StaticKey("0123456789abcdef0123456789abcdef01234567")),
            hints.clone(),
        )
        .with_corp_map_source(Arc::new(DynamicCorpMap(corp_map)));
        let found = runtime()
            .block_on(feed.new_items(FeedCursor::Start))
            .expect("수집");
        match found {
            DataAvailability::Available((items, _cursor)) => assert_eq!(items.len(), 1),
            DataAvailability::NoData | DataAvailability::NotConfigured => {
                panic!("공시가 있어야 한다");
            }
        }
        let url =
            NormalizedUrl::try_new("https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261112000019")
                .expect("주소");
        let linked: Vec<String> = hints
            .take(&url)
            .into_iter()
            .map(|id| id.as_str().to_owned())
            .collect();
        assert_eq!(linked, vec![String::from("005380"), String::from("005387")]);
        let _captured = feed_server.finish().expect("요청");
    }
}
