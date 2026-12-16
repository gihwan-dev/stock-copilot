#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{
        AccountLabel, AccountLabelError, BrokerText, CollectBatch, CollectRecord, CurrentHoldings,
        DecimalText, HoldingLine, MarketCode, NewsItem, RecordInstant, RecordText, RecordUrl,
        RecordValueError, SecretValue,
    };
    use application::{
        AccountSummary, CollectSink, LoadReport, RecordDate, RowCount, RunOutcome, RunRecord,
        SinkFailure, SinkTable, SinkTarget, TableCounts, TableLoad,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use notion_sink::{
        KEY_PROPERTY, MAX_LIST_PAGES, MAX_RETRY_AFTER, NOTION_VERSION, NotionEndpoint,
        NotionPageId, NotionPages, NotionSink, NotionToken, PaceClock, PageIdError, PagesError,
        REQUEST_INTERVAL, RequestPacer, TokenError, column_names,
    };
    use serde_json::Value;
    use testkit::{
        FakeCreateReply, FakeNotion, FakeNotionFault, FakeNotionRequest, FakeSelectSpacing,
        FakeTrash,
    };

    const TOKEN: &str = "ntn_FAKEtoken0000MARKER1234567890abcdefXYZ";
    const DATA_PAGE: &str = "1111111111111111111111111111aaaa";
    const TEST_PAGE: &str = "2222222222222222222222222222bbbb";

    #[derive(Debug, Default)]
    struct VirtualClock {
        now: RwLock<Duration>,
        sleeps: RwLock<Vec<Duration>>,
        reads: AtomicUsize,
    }

    impl VirtualClock {
        fn now(&self) -> Duration {
            *self.now.read().expect("clock")
        }

        fn sleeps(&self) -> Vec<Duration> {
            self.sleeps.read().expect("sleeps").clone()
        }

        fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }
    }

    impl PaceClock for VirtualClock {
        fn since_start(&self) -> Duration {
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.now()
        }

        fn sleep(&self, span: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let mut now = self.now.write().expect("clock");
            *now = now.saturating_add(span);
            self.sleeps.write().expect("sleeps").push(span);
            Box::pin(std::future::ready(()))
        }
    }

    fn block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    fn fake() -> FakeNotion {
        FakeNotion::start(TOKEN, &[DATA_PAGE, TEST_PAGE]).expect("fake notion")
    }

    fn pages() -> NotionPages {
        NotionPages::try_new(
            NotionPageId::parse(DATA_PAGE).expect("data page"),
            NotionPageId::parse(TEST_PAGE).expect("test page"),
        )
        .expect("pages")
    }

    #[test]
    fn the_same_page_cannot_serve_both_targets() {
        let same = NotionPageId::parse(TEST_PAGE).expect("page");
        let spelled = NotionPageId::parse(&TEST_PAGE.to_ascii_uppercase()).expect("page");
        assert_eq!(
            NotionPages::try_new(same, spelled),
            Err(PagesError::SamePage)
        );
    }

    fn sink(fake: &FakeNotion, clock: &Arc<VirtualClock>) -> NotionSink {
        let token = NotionToken::new(SecretValue::new(TOKEN.as_bytes().to_vec())).expect("token");
        let shared: Arc<dyn PaceClock> = Arc::<VirtualClock>::clone(clock);
        NotionSink::new(
            &NotionEndpoint::local(fake.port()).expect("endpoint"),
            &token,
            pages(),
            shared,
        )
        .expect("sink")
    }

    fn text(value: &str) -> RecordText {
        RecordText::try_new(String::from(value)).expect("text")
    }

    fn broker(value: &str) -> BrokerText {
        BrokerText::try_new(String::from(value)).expect("broker text")
    }

    fn decimal(value: &str) -> DecimalText {
        DecimalText::try_new(String::from(value)).expect("decimal")
    }

    fn instant(value: &str) -> RecordInstant {
        RecordInstant::try_new(String::from(value)).expect("instant")
    }

    fn news(id: &str) -> CollectRecord {
        CollectRecord::News(NewsItem {
            source: text("연합뉴스"),
            id: text(id),
            published_at: instant("2026-12-15T09:00:00+09:00"),
            title: text(&format!("기사 {id}")),
            url: RecordUrl::try_new(format!("https://news.example/{id}")).expect("url"),
            symbols: vec![text("005930")],
        })
    }

    fn holding(symbol: &str, value: &str) -> HoldingLine {
        HoldingLine {
            name: broker(&format!("종목 {symbol}")),
            symbol: text(symbol),
            market: MarketCode::Kr,
            sector: None,
            quantity: decimal("10"),
            average_price: decimal("70000"),
            current_price: decimal("71000.5"),
            market_value_krw: Some(decimal(value)),
            cost_krw: Some(decimal("700000")),
            pnl_krw: Some(decimal("-1500.25")),
            return_rate: Some(decimal("1.5")),
            weight: Some(decimal("33.3")),
            concentration: None,
        }
    }

    fn current(account: &str, lines: Vec<HoldingLine>) -> CollectRecord {
        CollectRecord::CurrentHoldings(CurrentHoldings {
            as_of: instant("2026-12-15T15:40:00+09:00"),
            account: AccountLabel::try_new(String::from(account)).expect("label"),
            holdings: lines,
        })
    }

    fn batch(records: Vec<CollectRecord>) -> CollectBatch {
        CollectBatch::try_new(records).expect("batch")
    }

    fn prepared(fake: &FakeNotion, clock: &Arc<VirtualClock>) {
        let created =
            block_on(sink(fake, clock).prepare_tables(SinkTarget::Test)).expect("prepare");
        assert_eq!(created.created, RowCount::new(8));
    }

    fn counts(report: &LoadReport, table: SinkTable) -> TableCounts {
        report
            .tables
            .iter()
            .find(|row| row.table == table)
            .map(|row| row.counts)
            .expect("table row")
    }

    fn assert_no_token(requests: &[FakeNotionRequest]) {
        for sent in requests {
            assert!(!sent.body.contains(TOKEN), "{}", sent.body);
            assert!(!sent.path.contains(TOKEN), "{}", sent.path);
            assert!(!sent.body.contains("MARKER"), "{}", sent.body);
        }
    }

    #[test]
    fn notion_init_creates_eight_tables_once_and_reuses_them() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        let first = block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Data)).expect("first");
        assert_eq!(first.created, RowCount::new(8));
        assert_eq!(first.existing, RowCount::new(0));
        let second =
            block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Data)).expect("second");
        assert_eq!(second.created, RowCount::new(0));
        assert_eq!(second.existing, RowCount::new(8));
        let mut titles = fake.database_titles(DATA_PAGE);
        titles.sort();
        let mut expected: Vec<String> = SinkTable::ALL.iter().map(ToString::to_string).collect();
        expected.sort();
        assert_eq!(titles, expected);
        assert_eq!(fake.database_titles(TEST_PAGE), Vec::<String>::new());
        for table in SinkTable::ALL {
            let schema = fake
                .database_schema(DATA_PAGE, &table.to_string())
                .expect("schema");
            assert!(
                schema.pointer(&format!("/{KEY_PROPERTY}/title")).is_some(),
                "{table}"
            );
            for name in column_names(table) {
                assert!(schema.get(name).is_some(), "{table} {name}");
            }
        }
    }

    #[test]
    fn notion_init_creates_only_missing_tables_and_handles_partial_replies() {
        let fake = fake();
        fake.add_database(TEST_PAGE, "뉴스");
        fake.add_database(TEST_PAGE, "다른 DB");
        fake.set_create_reply(FakeCreateReply::Partial);
        let clock = Arc::new(VirtualClock::default());
        let result =
            block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect("prepare");
        assert_eq!(result.created, RowCount::new(7));
        assert_eq!(result.existing, RowCount::new(1));
        assert_eq!(fake.database_titles(TEST_PAGE).len(), 9);
        let again = block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect("again");
        assert_eq!(again.created, RowCount::new(0));
        assert_eq!(fake.database_titles(TEST_PAGE).len(), 9);
    }

    #[test]
    fn requests_use_bearer_token_and_pinned_version() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let requests = fake.requests();
        assert_ne!(requests.len(), 0);
        for sent in &requests {
            assert_eq!(
                sent.authorization.as_deref(),
                Some(format!("Bearer {TOKEN}").as_str())
            );
            assert_eq!(sent.notion_version.as_deref(), Some(NOTION_VERSION));
        }
        assert_eq!(NOTION_VERSION, "2026-03-11");
        assert_no_token(&requests);
    }

    #[test]
    fn unknown_parent_and_rejected_token_are_reported_without_secrets() {
        let fake = FakeNotion::start(TOKEN, &[DATA_PAGE]).expect("fake");
        let clock = Arc::new(VirtualClock::default());
        let failure = block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test))
            .expect_err("missing parent");
        assert_eq!(failure, SinkFailure::ParentNotFound);
        let other = FakeNotion::start("different-token", &[DATA_PAGE, TEST_PAGE]).expect("fake");
        let refused =
            block_on(sink(&other, &clock).prepare_tables(SinkTarget::Data)).expect_err("401");
        assert_eq!(refused, SinkFailure::Unauthorized);
        for shown in [
            failure.to_string(),
            refused.to_string(),
            format!("{refused:?}"),
        ] {
            assert!(!shown.contains(TOKEN), "{shown}");
        }
        let built = sink(&fake, &clock);
        assert!(!format!("{built:?}").contains(TOKEN));
        let token = NotionToken::new(SecretValue::new(TOKEN.as_bytes().to_vec())).expect("token");
        assert!(!format!("{token:?}").contains(TOKEN));
        assert_eq!(
            NotionToken::new(SecretValue::new(b"  ".to_vec())).expect_err("blank"),
            TokenError::Empty
        );
        assert_eq!(
            NotionToken::new(SecretValue::new(b"bad token".to_vec())).expect_err("space"),
            TokenError::NotHeaderSafe
        );
    }

    #[test]
    fn page_ids_accept_dashed_and_compact_forms_only() {
        let dashed = NotionPageId::parse("1111aaaa-2222-3333-4444-5555BBBB6666").expect("dashed");
        assert_eq!(dashed.as_str(), "1111aaaa2222333344445555bbbb6666");
        assert_eq!(NotionPageId::parse("1234"), Err(PageIdError::Invalid));
        assert_eq!(
            NotionPageId::parse("zz11aaaa222233334444555566667777"),
            Err(PageIdError::Invalid)
        );
        assert_eq!(
            NotionPageId::parse(" 1111aaaa222233334444555566667777 ")
                .expect("trimmed")
                .as_str(),
            "1111aaaa222233334444555566667777"
        );
    }

    #[test]
    fn loading_the_same_append_only_input_twice_keeps_row_count() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let input = batch((1_u8..=5).map(|index| news(&format!("n{index}"))).collect());
        let first =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &input)).expect("first");
        assert_eq!(counts(&first, SinkTable::News).added, RowCount::new(5));
        let second =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &input)).expect("second");
        let news_counts = counts(&second, SinkTable::News);
        assert_eq!(news_counts.added, RowCount::new(0));
        assert_eq!(news_counts.skipped, RowCount::new(5));
        assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 5);
        let duplicated = batch(vec![news("n9"), news("n9")]);
        let third = block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &duplicated))
            .expect("third");
        assert_eq!(counts(&third, SinkTable::News).added, RowCount::new(1));
        assert_eq!(counts(&third, SinkTable::News).skipped, RowCount::new(1));
        assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 6);
        assert_eq!(fake.active_rows(DATA_PAGE, "뉴스").len(), 0);
    }

    #[test]
    fn amounts_are_copied_as_numbers_without_calculation() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let summary = CollectRecord::AccountSummary(AccountSummary {
            date: RecordDate::try_new(String::from("2026-12-15")).expect("date"),
            account: AccountLabel::try_new(String::from("계좌 1")).expect("label"),
            total_market_value_krw: Some(decimal("123456789.12")),
            cash_krw: Some(decimal("0")),
            total_assets_krw: None,
            unrealized_pnl_krw: Some(decimal("-2500")),
            realized_pnl_krw: None,
            return_rate: Some(decimal("3.25")),
            max_holding_weight: None,
            top3_weight: None,
            max_sector_weight: None,
            hhi: Some(decimal("0.21")),
            effective_holdings: Some(decimal("4.7")),
            concentration: Some(broker("주의")),
            fx_rate: None,
            fx_as_of: None,
            daily_pnl_krw: None,
        });
        let report =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &batch(vec![summary])))
                .expect("load");
        assert_eq!(
            counts(&report, SinkTable::AccountSummaries).added,
            RowCount::new(1)
        );
        let rows = fake.active_rows(TEST_PAGE, "계좌 요약");
        let row = rows.first().expect("row");
        assert_eq!(row.key, "2026-12-15|계좌 1");
        let number = |name: &str| row.properties.pointer(&format!("/{name}/number")).cloned();
        assert_eq!(
            number("총평가금액(원)"),
            Some(serde_json::json!(123_456_789.12_f64))
        );
        assert_eq!(
            number("주문 가능 현금(원)"),
            Some(serde_json::json!(0.0_f64))
        );
        assert_eq!(number("총자산(원)"), Some(Value::Null));
        assert_eq!(
            number("평가 손익(원)"),
            Some(serde_json::json!(-2500.0_f64))
        );
        assert_eq!(number("HHI"), Some(serde_json::json!(0.21_f64)));
        assert_eq!(
            row.properties.pointer("/쏠림 상태/select/name"),
            Some(&Value::String(String::from("주의")))
        );
    }

    #[test]
    fn invalid_number_text_cannot_reach_the_adapter() {
        for broken in ["12x", "1e3", "1,000", ""] {
            assert_eq!(
                DecimalText::try_new(String::from(broken)),
                Err(RecordValueError::InvalidDecimal),
                "{broken}"
            );
        }
    }

    #[test]
    fn current_holdings_overwrite_and_archive_sold_symbols_per_account() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let first = batch(vec![
            current(
                "계좌 1",
                vec![holding("005930", "710000"), holding("000660", "500000")],
            ),
            current("계좌 2", vec![holding("035420", "300000")]),
        ]);
        let loaded =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &first)).expect("first");
        assert_eq!(
            counts(&loaded, SinkTable::CurrentHoldings).added,
            RowCount::new(3)
        );
        let second = batch(vec![current(
            "계좌 1",
            vec![holding("005930", "999999"), holding("373220", "100000")],
        )]);
        let reloaded =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &second)).expect("second");
        let holding_counts = counts(&reloaded, SinkTable::CurrentHoldings);
        assert_eq!(holding_counts.updated, RowCount::new(1));
        assert_eq!(holding_counts.added, RowCount::new(1));
        assert_eq!(holding_counts.archived, RowCount::new(1));
        let mut keys: Vec<String> = fake
            .active_rows(TEST_PAGE, "현재 보유")
            .into_iter()
            .map(|row| row.key)
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            ["계좌 1|KR|005930", "계좌 1|KR|373220", "계좌 2|KR|035420"]
        );
        let samsung = fake
            .active_rows(TEST_PAGE, "현재 보유")
            .into_iter()
            .find(|row| row.key == "계좌 1|KR|005930")
            .expect("updated row");
        assert_eq!(
            samsung.properties.pointer("/평가금액(원)/number"),
            Some(&serde_json::json!(999_999.0_f64))
        );
        let again =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &second)).expect("third");
        assert_eq!(
            counts(&again, SinkTable::CurrentHoldings).added,
            RowCount::new(0)
        );
        assert_eq!(fake.active_rows(TEST_PAGE, "현재 보유").len(), 3);
        let emptied = batch(vec![current("계좌 2", Vec::new())]);
        let cleared = block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &emptied))
            .expect("emptied");
        assert_eq!(
            counts(&cleared, SinkTable::CurrentHoldings).archived,
            RowCount::new(1)
        );
        assert_eq!(fake.active_rows(TEST_PAGE, "현재 보유").len(), 2);
    }

    #[test]
    fn a_mid_run_server_failure_is_recovered_by_rerunning() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let input = batch((1_u8..=6).map(|index| news(&format!("r{index}"))).collect());
        let start = fake.requests().len();
        let directory_and_query = 4 + 1 + 1;
        let fifth_create = start + directory_and_query + 5;
        for retry in 0..4 {
            fake.inject(fifth_create + retry, FakeNotionFault::Status(500));
        }
        let first =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &input)).expect("first");
        let requests = fake.requests();
        let failed_request = requests.get(fifth_create - 1).expect("fifth create");
        assert_eq!(
            (failed_request.verb.as_str(), failed_request.path.as_str()),
            ("POST", "/v1/pages")
        );
        let news_counts = counts(&first, SinkTable::News);
        assert_eq!(news_counts.added, RowCount::new(5));
        assert_eq!(news_counts.failed, RowCount::new(1));
        assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 5);
        let second =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &input)).expect("second");
        assert_eq!(counts(&second, SinkTable::News).added, RowCount::new(1));
        assert_eq!(counts(&second, SinkTable::News).skipped, RowCount::new(5));
        assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 6);
        assert_eq!(first.outcome(), RunOutcome::PartiallyFailed);
        assert_eq!(second.outcome(), RunOutcome::Succeeded);
    }

    #[test]
    fn a_single_server_error_is_retried_with_backoff() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        fake.inject(1, FakeNotionFault::Status(503));
        prepared(&fake, &clock);
        assert!(clock.sleeps().contains(&Duration::from_secs(1)));
    }

    #[test]
    fn server_errors_stop_after_the_retry_limit() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        for number in 1..=10 {
            fake.inject(number, FakeNotionFault::Status(500));
        }
        let failure =
            block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect_err("5xx");
        assert_eq!(failure, SinkFailure::ServiceTrouble);
        assert_eq!(fake.requests().len(), 3);
    }

    #[test]
    fn rate_limits_follow_retry_after_and_stop_after_the_limit() {
        let server = fake();
        let clock = Arc::new(VirtualClock::default());
        server.inject(1, FakeNotionFault::RateLimited(Some(7)));
        server.inject(2, FakeNotionFault::RateLimited(None));
        prepared(&server, &clock);
        let sleeps = clock.sleeps();
        assert!(sleeps.contains(&Duration::from_secs(7)), "{sleeps:?}");
        assert!(sleeps.contains(&Duration::from_secs(1)), "{sleeps:?}");
        let limited = fake();
        for number in 1..=10 {
            limited.inject(number, FakeNotionFault::RateLimited(Some(2)));
        }
        let failure =
            block_on(sink(&limited, &clock).prepare_tables(SinkTarget::Test)).expect_err("429");
        assert_eq!(failure, SinkFailure::RateLimited);
        assert_eq!(limited.requests().len(), 4);
    }

    #[test]
    fn requests_are_paced_to_at_most_three_per_second() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let total = fake.requests().len();
        assert!(total > 8);
        assert_eq!(clock.reads(), total);
        let minimum = REQUEST_INTERVAL.saturating_mul(u32::try_from(total - 1).expect("count"));
        assert!(clock.now() >= minimum, "{:?} < {minimum:?}", clock.now());
        assert!(REQUEST_INTERVAL.saturating_mul(3) > Duration::from_secs(1));
    }

    #[test]
    fn pacer_spaces_every_four_acquisitions_over_more_than_a_second() {
        let clock = Arc::new(VirtualClock::default());
        let shared: Arc<dyn PaceClock> = Arc::<VirtualClock>::clone(&clock);
        let pacer = RequestPacer::new(shared);
        let mut sent = Vec::new();
        for _ in 0_u8..10 {
            block_on(pacer.acquire());
            sent.push(clock.now());
        }
        for (first, fourth) in sent.iter().zip(sent.iter().skip(3)) {
            let span = fourth.saturating_sub(*first);
            assert!(span > Duration::from_secs(1), "{span:?}");
        }
    }

    #[test]
    fn loading_without_tables_fails_before_writing() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        let failure =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &batch(vec![news("x")])))
                .expect_err("missing");
        assert_eq!(failure, SinkFailure::TablesMissing);
        assert!(fake.requests().iter().all(|sent| sent.verb == "GET"));
    }

    #[test]
    fn run_records_store_time_target_outcome_and_counts() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let at = Timestamp::from_parts(
            UnixSeconds::new(1_797_292_800),
            Nanosecond::new(5),
            OffsetSeconds::new(32_400),
        )
        .expect("time");
        let run = RunRecord {
            at,
            target: SinkTarget::Test,
            outcome: RunOutcome::PartiallyFailed,
            report: LoadReport {
                tables: vec![TableLoad {
                    table: SinkTable::News,
                    counts: TableCounts {
                        added: RowCount::new(2),
                        updated: RowCount::new(0),
                        skipped: RowCount::new(3),
                        failed: RowCount::new(1),
                        archived: RowCount::new(0),
                        deduplicated: RowCount::new(0),
                    },
                }],
            },
        };
        block_on(sink(&fake, &clock).record_run(SinkTarget::Test, &run)).expect("run");
        let rows = fake.active_rows(TEST_PAGE, "실행 기록");
        assert_run_row(rows.first().expect("run row"));
    }

    fn assert_run_row(row: &testkit::FakeNotionRow) {
        assert_eq!(
            row.properties.pointer("/실행 시각/date/start"),
            Some(&Value::String(String::from(
                "2026-12-15T09:00:00.000000005+09:00"
            )))
        );
        assert_eq!(
            row.properties.pointer("/대상/select/name"),
            Some(&Value::String(String::from("test")))
        );
        assert_eq!(
            row.properties.pointer("/결과/select/name"),
            Some(&Value::String(String::from("일부 실패")))
        );
        assert_eq!(
            row.properties.pointer("/추가/number"),
            Some(&serde_json::json!(2_u8))
        );
        assert_eq!(
            row.properties.pointer("/건너뜀/number"),
            Some(&serde_json::json!(3_u8))
        );
        assert_eq!(
            row.properties.pointer("/실패/number"),
            Some(&serde_json::json!(1_u8))
        );
        assert_eq!(
            row.properties
                .pointer("/종류별 결과/rich_text/0/text/content"),
            Some(&Value::String(String::from(
                "뉴스: 추가 2, 갱신 0, 건너뜀 3, 실패 1, 보관 0, 중복 정리 0"
            )))
        );
    }

    const FIRST_NEWS_CREATE: usize = 4 + 1 + 1 + 1;

    fn load(
        fake: &FakeNotion,
        clock: &Arc<VirtualClock>,
        records: Vec<CollectRecord>,
    ) -> LoadReport {
        block_on(sink(fake, clock).load_records(SinkTarget::Test, &batch(records))).expect("load")
    }

    fn unique_keys(fake: &FakeNotion, title: &str) -> usize {
        let keys: std::collections::BTreeSet<String> = fake
            .active_rows(TEST_PAGE, title)
            .into_iter()
            .map(|row| row.key)
            .collect();
        keys.len()
    }

    fn page_posts(fake: &FakeNotion, from: usize) -> usize {
        fake.requests()
            .iter()
            .skip(from)
            .filter(|sent| sent.verb == "POST" && sent.path == "/v1/pages")
            .count()
    }

    #[test]
    fn uncertain_page_creates_are_checked_before_sending_again() {
        let faults = [
            FakeNotionFault::AfterApply(502),
            FakeNotionFault::AfterApply(500),
            FakeNotionFault::AfterApply(504),
            FakeNotionFault::AfterApply(409),
            FakeNotionFault::Status(409),
            FakeNotionFault::Status(503),
        ];
        for fault in faults {
            let fake = fake();
            let clock = Arc::new(VirtualClock::default());
            prepared(&fake, &clock);
            let start = fake.requests().len();
            fake.inject(start + FIRST_NEWS_CREATE, fault.clone());
            let records: Vec<CollectRecord> = ["a", "b", "c"].into_iter().map(news).collect();
            let first = load(&fake, &clock, records.clone());
            assert_eq!(
                counts(&first, SinkTable::News).added,
                RowCount::new(3),
                "{fault:?}"
            );
            assert_eq!(
                counts(&first, SinkTable::News).failed,
                RowCount::new(0),
                "{fault:?}"
            );
            assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 3, "{fault:?}");
            assert_eq!(unique_keys(&fake, "뉴스"), 3, "{fault:?}");
            assert!(
                clock.sleeps().contains(&Duration::from_secs(1)),
                "{fault:?}"
            );
            let again = load(&fake, &clock, records);
            assert_eq!(counts(&again, SinkTable::News).skipped, RowCount::new(3));
            assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 3, "{fault:?}");
        }
    }

    #[test]
    fn uncertain_current_holdings_creates_do_not_duplicate_rows() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let start = fake.requests().len();
        fake.inject(start + FIRST_NEWS_CREATE, FakeNotionFault::AfterApply(500));
        let holdings = vec![current(
            "계좌 1",
            vec![holding("005930", "710000"), holding("000660", "500000")],
        )];
        let report = load(&fake, &clock, holdings);
        assert_eq!(
            counts(&report, SinkTable::CurrentHoldings).added,
            RowCount::new(2)
        );
        assert_eq!(fake.active_rows(TEST_PAGE, "현재 보유").len(), 2);
        assert_eq!(unique_keys(&fake, "현재 보유"), 2);
    }

    #[test]
    fn uncertain_database_creates_are_checked_before_sending_again() {
        for fault in [
            FakeNotionFault::AfterApply(504),
            FakeNotionFault::Status(502),
        ] {
            let fake = fake();
            let clock = Arc::new(VirtualClock::default());
            fake.inject(2, fault.clone());
            let created =
                block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect("prepare");
            assert_eq!(created.created, RowCount::new(8), "{fault:?}");
            assert_eq!(fake.database_titles(TEST_PAGE).len(), 8, "{fault:?}");
            let again =
                block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect("again");
            assert_eq!(again.existing, RowCount::new(8), "{fault:?}");
        }
    }

    fn sample_run() -> RunRecord {
        RunRecord {
            at: Timestamp::from_parts(
                UnixSeconds::new(1_797_292_800),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("time"),
            target: SinkTarget::Test,
            outcome: RunOutcome::Succeeded,
            report: LoadReport::default(),
        }
    }

    #[test]
    fn an_uncertain_run_record_create_leaves_one_row() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let start = fake.requests().len();
        fake.inject(start + RUN_LOG_CREATE, FakeNotionFault::AfterApply(502));
        block_on(sink(&fake, &clock).record_run(SinkTarget::Test, &sample_run())).expect("run");
        assert_eq!(fake.active_rows(TEST_PAGE, "실행 기록").len(), 1);
        assert_eq!(page_posts(&fake, start), 1);
    }

    const RUN_LOG_CREATE: usize = 4 + 1 + 1 + 1;

    fn later_run(seconds: i64) -> RunRecord {
        let mut run = sample_run();
        run.at = Timestamp::from_parts(
            UnixSeconds::new(1_797_292_800_i64.saturating_add(seconds)),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("time");
        run
    }

    fn record(fake: &FakeNotion, clock: &Arc<VirtualClock>, run: &RunRecord) {
        block_on(sink(fake, clock).record_run(SinkTarget::Test, run)).expect("run");
    }

    #[test]
    fn run_log_duplicates_are_reduced_before_writing() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        record(&fake, &clock, &sample_run());
        let first = fake.active_rows(TEST_PAGE, "실행 기록");
        assert_eq!(first.len(), 1);
        let key = first.first().map(|row| row.key.clone()).expect("key");
        fake.duplicate_row(TEST_PAGE, "실행 기록", &key);
        fake.duplicate_row(TEST_PAGE, "실행 기록", &key);
        assert_eq!(fake.active_rows(TEST_PAGE, "실행 기록").len(), 3);
        let start = fake.requests().len();
        record(&fake, &clock, &sample_run());
        assert_eq!(page_posts(&fake, start), 0);
        let rows = fake.active_rows(TEST_PAGE, "실행 기록");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows.first().map(|row| row.id.clone()),
            first.first().map(|row| row.id.clone())
        );
        record(&fake, &clock, &later_run(60));
        assert_eq!(fake.active_rows(TEST_PAGE, "실행 기록").len(), 2);
        assert_eq!(unique_keys(&fake, "실행 기록"), 2);
    }

    #[test]
    fn lagging_queries_after_an_uncertain_run_log_create_converge_on_the_next_run() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        fake.set_query_lag(1);
        let start = fake.requests().len();
        fake.inject(start + RUN_LOG_CREATE, FakeNotionFault::AfterApply(500));
        record(&fake, &clock, &sample_run());
        assert_eq!(fake.active_rows(TEST_PAGE, "실행 기록").len(), 2);
        assert_eq!(unique_keys(&fake, "실행 기록"), 1);
        fake.set_query_lag(0);
        record(&fake, &clock, &later_run(60));
        assert_eq!(fake.active_rows(TEST_PAGE, "실행 기록").len(), 2);
        assert_eq!(unique_keys(&fake, "실행 기록"), 2);
    }

    #[test]
    fn rate_limited_creates_are_checked_before_sending_again() {
        let faults = [
            (FakeNotionFault::AfterApply(429), Duration::from_secs(1)),
            (
                FakeNotionFault::RateLimited(Some(7)),
                Duration::from_secs(7),
            ),
        ];
        for (fault, wait) in faults {
            let fake = fake();
            let clock = Arc::new(VirtualClock::default());
            fake.inject(2, fault.clone());
            let created =
                block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect("prepare");
            assert_eq!(created.created, RowCount::new(8), "{fault:?}");
            assert_eq!(fake.database_titles(TEST_PAGE).len(), 8, "{fault:?}");
            assert!(clock.sleeps().contains(&wait), "{fault:?}");
            let start = fake.requests().len();
            fake.inject(start + FIRST_NEWS_CREATE, fault.clone());
            let report = load(&fake, &clock, vec![news("a"), news("b")]);
            assert_eq!(
                counts(&report, SinkTable::News).added,
                RowCount::new(2),
                "{fault:?}"
            );
            assert_eq!(
                counts(&report, SinkTable::News).failed,
                RowCount::new(0),
                "{fault:?}"
            );
            assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 2, "{fault:?}");
            assert_eq!(unique_keys(&fake, "뉴스"), 2, "{fault:?}");
            let run_start = fake.requests().len();
            fake.inject(run_start + RUN_LOG_CREATE, fault.clone());
            record(&fake, &clock, &sample_run());
            assert_eq!(
                fake.active_rows(TEST_PAGE, "실행 기록").len(),
                1,
                "{fault:?}"
            );
        }
    }

    #[test]
    fn run_records_that_cannot_be_written_keep_their_own_error() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let start = fake.requests().len();
        let mut run = sample_run();
        run.report.tables = (0_u8..80)
            .map(|_index| TableLoad {
                table: SinkTable::DailyPrices,
                counts: TableCounts::default(),
            })
            .collect();
        let failure =
            block_on(sink(&fake, &clock).record_run(SinkTarget::Test, &run)).expect_err("too long");
        assert_eq!(failure, SinkFailure::InvalidRecord);
        assert_eq!(fake.requests().len(), start);
    }

    #[test]
    fn existing_duplicates_are_reduced_to_the_oldest_page() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let records = vec![news("d1"), news("d2")];
        load(&fake, &clock, records.clone());
        let original = fake
            .active_rows(TEST_PAGE, "뉴스")
            .into_iter()
            .find(|row| row.key == "연합뉴스|d1")
            .expect("original");
        fake.duplicate_row(TEST_PAGE, "뉴스", "연합뉴스|d1");
        fake.duplicate_row(TEST_PAGE, "뉴스", "연합뉴스|d1");
        assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 4);
        let report = load(&fake, &clock, records);
        let news_counts = counts(&report, SinkTable::News);
        assert_eq!(news_counts.deduplicated, RowCount::new(2));
        assert_eq!(news_counts.skipped, RowCount::new(2));
        let remaining = fake.active_rows(TEST_PAGE, "뉴스");
        assert_eq!(remaining.len(), 2);
        assert!(remaining.iter().any(|row| row.id == original.id));
    }

    #[test]
    fn archiving_sold_holdings_covers_duplicate_pages_left_behind() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        load(
            &fake,
            &clock,
            vec![current(
                "계좌 1",
                vec![holding("005930", "1"), holding("000660", "2")],
            )],
        );
        fake.duplicate_row(TEST_PAGE, "현재 보유", "계좌 1|KR|000660");
        let start = fake.requests().len();
        let dedupe_patch = start + 4 + 1 + 1 + 2 + 1;
        for retry in 0..3 {
            fake.inject(dedupe_patch + retry, FakeNotionFault::Status(500));
        }
        let report = load(
            &fake,
            &clock,
            vec![current("계좌 1", vec![holding("005930", "3")])],
        );
        let holding_counts = counts(&report, SinkTable::CurrentHoldings);
        assert_eq!(holding_counts.failed, RowCount::new(1));
        assert_eq!(holding_counts.archived, RowCount::new(2));
        assert_eq!(holding_counts.updated, RowCount::new(1));
        let keys: Vec<String> = fake
            .active_rows(TEST_PAGE, "현재 보유")
            .into_iter()
            .map(|row| row.key)
            .collect();
        assert_eq!(keys, ["계좌 1|KR|005930"]);
    }

    fn database_patches(fake: &FakeNotion) -> usize {
        fake.requests()
            .iter()
            .filter(|sent| sent.verb == "PATCH" && sent.path.starts_with("/v1/databases/"))
            .count()
    }

    fn news_row_in(fake: &FakeNotion, database_id: &str) {
        let properties = serde_json::json!({
            KEY_PROPERTY: { "title": [{ "type": "text", "text": { "content": "연합뉴스|old" } }] },
        });
        fake.insert_database_row(database_id, &properties);
    }

    fn database_ids(fake: &FakeNotion, title: &str) -> Vec<String> {
        fake.databases(TEST_PAGE, title)
            .into_iter()
            .map(|(id, _state)| id)
            .collect()
    }

    fn database_states(fake: &FakeNotion, title: &str) -> Vec<FakeTrash> {
        fake.databases(TEST_PAGE, title)
            .into_iter()
            .map(|(_id, state)| state)
            .collect()
    }

    #[test]
    fn a_later_duplicate_database_with_rows_stops_the_run() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        fake.add_database(TEST_PAGE, "뉴스");
        let later = database_ids(&fake, "뉴스").last().cloned().expect("later");
        news_row_in(&fake, &later);
        for _attempt in 0_u8..2 {
            let prepare =
                block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect_err("dup");
            assert_eq!(prepare, SinkFailure::DuplicateTables);
        }
        let loading =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &batch(vec![news("x")])))
                .expect_err("dup");
        assert_eq!(loading, SinkFailure::DuplicateTables);
        let logging = block_on(sink(&fake, &clock).record_run(SinkTarget::Test, &sample_run()))
            .expect_err("dup");
        assert_eq!(logging, SinkFailure::DuplicateTables);
        assert_eq!(database_patches(&fake), 0);
        assert_eq!(page_posts(&fake, 0), 0);
        assert_eq!(
            database_states(&fake, "뉴스"),
            [FakeTrash::Active, FakeTrash::Active]
        );
    }

    #[test]
    fn an_uncertain_database_create_that_left_a_twin_converges_on_the_next_run() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        fake.inject(2, FakeNotionFault::AfterApply(504));
        fake.inject(
            3,
            FakeNotionFault::Body(serde_json::json!({
                "object": "list", "results": [], "has_more": false, "next_cursor": null,
            })),
        );
        let first = block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect("first");
        assert_eq!(first.created, RowCount::new(8));
        let twins = database_ids(&fake, "현재 보유");
        assert_eq!(twins.len(), 2);
        let second =
            block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect("second");
        assert_eq!(second.existing, RowCount::new(8));
        assert_eq!(second.created, RowCount::new(0));
        assert_eq!(
            database_states(&fake, "현재 보유"),
            [FakeTrash::Active, FakeTrash::Trashed]
        );
        assert_eq!(fake.database_titles(TEST_PAGE).len(), 8);
        let report = block_on(sink(&fake, &clock).load_records(
            SinkTarget::Test,
            &batch(vec![current("계좌 1", vec![holding("005930", "1")])]),
        ))
        .expect("load");
        assert_eq!(
            counts(&report, SinkTable::CurrentHoldings).added,
            RowCount::new(1)
        );
        record(&fake, &clock, &sample_run());
        assert_eq!(database_patches(&fake), 1);
        let kept = twins.first().cloned().expect("earliest");
        let rows = fake.active_rows(TEST_PAGE, "현재 보유");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            fake.databases(TEST_PAGE, "현재 보유").first(),
            Some(&(kept, FakeTrash::Active))
        );
    }

    #[test]
    fn empty_later_twins_are_trashed_and_the_earliest_with_rows_is_kept() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        load(&fake, &clock, vec![news("keep")]);
        fake.add_database(TEST_PAGE, "뉴스");
        fake.add_database(TEST_PAGE, "뉴스");
        let prepared_again =
            block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect("prepare");
        assert_eq!(prepared_again.existing, RowCount::new(8));
        assert_eq!(
            database_states(&fake, "뉴스"),
            [FakeTrash::Active, FakeTrash::Trashed, FakeTrash::Trashed]
        );
        assert_eq!(database_patches(&fake), 2);
        let again = load(&fake, &clock, vec![news("keep"), news("new")]);
        assert_eq!(counts(&again, SinkTable::News).skipped, RowCount::new(1));
        assert_eq!(counts(&again, SinkTable::News).added, RowCount::new(1));
        assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 2);
        assert_eq!(database_patches(&fake), 2);
    }

    #[test]
    fn cursors_are_passed_through_unchanged() {
        let fake = fake();
        let suffix = "+/=&? é%25";
        fake.set_cursor_suffix(suffix);
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let records: Vec<CollectRecord> = ["p1", "p2", "p3", "p4", "p5"]
            .into_iter()
            .map(news)
            .collect();
        load(&fake, &clock, records.clone());
        let again = load(&fake, &clock, records);
        assert_eq!(counts(&again, SinkTable::News).skipped, RowCount::new(5));
        assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 5);
        let requests = fake.requests();
        assert!(requests.iter().any(|sent| {
            sent.path
                .ends_with("start_cursor=c2%2B%2F%3D%26%3F+%C3%A9%2525")
        }));
        let body_cursor = format!("\"start_cursor\":\"c2{suffix}\"");
        assert!(requests.iter().any(|sent| sent.body.contains(&body_cursor)));
    }

    #[test]
    fn broken_pagination_is_an_invalid_response() {
        let bodies = [
            serde_json::json!({ "results": [], "has_more": true, "next_cursor": null }),
            serde_json::json!({ "results": [], "has_more": true }),
            serde_json::json!({ "results": [], "has_more": true, "next_cursor": 5_u8 }),
            serde_json::json!({ "results": [], "has_more": true, "next_cursor": "" }),
            serde_json::json!({ "results": [], "has_more": "yes", "next_cursor": "c1" }),
        ];
        for body in bodies {
            let fake = fake();
            let clock = Arc::new(VirtualClock::default());
            fake.inject(1, FakeNotionFault::Body(body.clone()));
            let failure =
                block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect_err("page");
            assert_eq!(failure, SinkFailure::InvalidResponse, "{body}");
            assert_eq!(fake.requests().len(), 1);
        }
        let repeated = fake();
        let clock = Arc::new(VirtualClock::default());
        let same = serde_json::json!({ "results": [], "has_more": true, "next_cursor": "same" });
        repeated.inject(1, FakeNotionFault::Body(same.clone()));
        repeated.inject(2, FakeNotionFault::Body(same));
        let failure =
            block_on(sink(&repeated, &clock).prepare_tables(SinkTarget::Test)).expect_err("loop");
        assert_eq!(failure, SinkFailure::InvalidResponse);
        assert_eq!(repeated.requests().len(), 2);
    }

    #[test]
    fn pagination_stops_at_the_page_limit() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        for number in 1..=MAX_LIST_PAGES + 1 {
            let page = serde_json::json!({
                "results": [],
                "has_more": true,
                "next_cursor": format!("p{number}"),
            });
            fake.inject(number, FakeNotionFault::Body(page));
        }
        let failure =
            block_on(sink(&fake, &clock).prepare_tables(SinkTarget::Test)).expect_err("limit");
        assert_eq!(failure, SinkFailure::InvalidResponse);
        assert_eq!(fake.requests().len(), MAX_LIST_PAGES);
    }

    #[test]
    fn retry_after_beyond_the_limit_fails_at_once() {
        let limited = fake();
        let clock = Arc::new(VirtualClock::default());
        let beyond = MAX_RETRY_AFTER.as_secs() + 1;
        limited.inject(1, FakeNotionFault::RateLimited(Some(beyond)));
        let failure =
            block_on(sink(&limited, &clock).prepare_tables(SinkTarget::Test)).expect_err("429");
        assert_eq!(failure, SinkFailure::RateLimited);
        assert_eq!(limited.requests().len(), 1);
        assert!(clock.sleeps().iter().all(|span| *span < MAX_RETRY_AFTER));
        let edge = fake();
        let waited = Arc::new(VirtualClock::default());
        edge.inject(
            1,
            FakeNotionFault::RateLimited(Some(MAX_RETRY_AFTER.as_secs())),
        );
        edge.inject(2, FakeNotionFault::RetryAfterText("1.5"));
        prepared(&edge, &waited);
        assert!(waited.sleeps().contains(&MAX_RETRY_AFTER));
        assert!(waited.sleeps().contains(&Duration::from_secs(1)));
        assert!(!waited.sleeps().contains(&Duration::from_millis(1500)));
    }

    fn row_fails(fake: &FakeNotion, clock: &Arc<VirtualClock>, record: CollectRecord) {
        let table = record.table();
        let start = fake.requests().len();
        let report = load(fake, clock, vec![record]);
        assert_eq!(counts(&report, table).failed, RowCount::new(1), "{table}");
        assert_eq!(page_posts(fake, start), 0, "{table}");
    }

    #[test]
    fn reserved_characters_long_text_and_lossy_numbers_fail_the_row() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let mut piped = news("a|b");
        if let CollectRecord::News(item) = &mut piped {
            item.id = text("a|b");
        }
        row_fails(&fake, &clock, piped);
        let mut comma = news("c1");
        if let CollectRecord::News(item) = &mut comma {
            item.source = text("연합,뉴스");
        }
        row_fails(&fake, &clock, comma);
        assert_eq!(
            RecordText::try_new("가".repeat(2001)),
            Err(RecordValueError::TooLong)
        );
        let mut sector = holding("005930", "1");
        sector.sector = Some(broker("반도체,IT"));
        row_fails(&fake, &clock, current("계좌 1", vec![sector]));
        let mut wide = holding("005930", "1");
        wide.sector = Some(broker(&"가".repeat(101)));
        row_fails(&fake, &clock, current("계좌 1", vec![wide]));
        assert_eq!(
            DecimalText::try_new(String::from("1234567890.123456")),
            Err(RecordValueError::TooPrecise)
        );
        assert_eq!(fake.active_rows(TEST_PAGE, "뉴스").len(), 0);
        assert_eq!(fake.active_rows(TEST_PAGE, "현재 보유").len(), 0);
        let exact = load(
            &fake,
            &clock,
            vec![current(
                "계좌 1",
                vec![holding("005930", "123456789012345")],
            )],
        );
        assert_eq!(
            counts(&exact, SinkTable::CurrentHoldings).added,
            RowCount::new(1)
        );
    }

    #[test]
    fn different_account_names_cannot_share_a_select_value() {
        assert_eq!(
            AccountLabel::try_new(String::from("계좌,1")),
            Err(AccountLabelError::ReservedSeparator)
        );
        assert_eq!(
            AccountLabel::try_new(String::from("계좌|1")),
            Err(AccountLabelError::ReservedSeparator)
        );
        assert_eq!(
            AccountLabel::try_new(String::from("계좌  1")),
            Err(AccountLabelError::Unnormalized)
        );
    }

    fn existing_holding(fake: &FakeNotion, key: &str, account: Option<&str>) {
        let mut properties = serde_json::json!({
            KEY_PROPERTY: { "title": [{ "type": "text", "text": { "content": key } }] },
        });
        if let (Some(name), Some(object)) = (account, properties.as_object_mut()) {
            object.insert(
                String::from("계좌"),
                serde_json::json!({ "select": { "name": name } }),
            );
        }
        fake.insert_row(TEST_PAGE, "현재 보유", &properties);
    }

    fn holding_state(fake: &FakeNotion, key: &str) -> Vec<FakeTrash> {
        fake.rows(TEST_PAGE, "현재 보유")
            .into_iter()
            .filter(|row| row.key == key)
            .map(|row| row.trashed)
            .collect()
    }

    #[test]
    fn sold_holdings_are_judged_by_key_prefix_not_by_select_name() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        fake.set_select_spacing(FakeSelectSpacing::Squashed);
        existing_holding(&fake, "계좌  1|KR|005930", Some("계좌 1"));
        existing_holding(&fake, "계좌 10|KR|005930", Some("계좌 10"));
        existing_holding(&fake, "계좌 1|KR|035720", None);
        existing_holding(&fake, "계좌 1|KR|000660", Some("다른 이름"));
        let report = load(
            &fake,
            &clock,
            vec![current("계좌 1", vec![holding("005930", "1")])],
        );
        let holding_counts = counts(&report, SinkTable::CurrentHoldings);
        assert_eq!(holding_counts.added, RowCount::new(1));
        assert_eq!(holding_counts.archived, RowCount::new(2));
        assert_eq!(holding_counts.failed, RowCount::new(0));
        assert_eq!(
            holding_state(&fake, "계좌  1|KR|005930"),
            vec![FakeTrash::Active]
        );
        assert_eq!(
            holding_state(&fake, "계좌 10|KR|005930"),
            vec![FakeTrash::Active]
        );
        assert_eq!(
            holding_state(&fake, "계좌 1|KR|035720"),
            vec![FakeTrash::Trashed]
        );
        assert_eq!(
            holding_state(&fake, "계좌 1|KR|000660"),
            vec![FakeTrash::Trashed]
        );
        assert_eq!(
            holding_state(&fake, "계좌 1|KR|005930"),
            vec![FakeTrash::Active]
        );
    }

    #[test]
    fn malformed_existing_page_ids_are_invalid_responses() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let start = fake.requests().len();
        fake.inject(
            start + 6,
            FakeNotionFault::Body(serde_json::json!({
                "results": [{
                    "object": "page",
                    "id": "not-a-notion-id!",
                    "properties": { "키": { "title": [{ "plain_text": "연합뉴스|x" }] } },
                }],
                "has_more": false,
                "next_cursor": null,
            })),
        );
        let report = load(&fake, &clock, vec![news("x"), news("y")]);
        assert_eq!(counts(&report, SinkTable::News).failed, RowCount::new(2));
        assert_eq!(page_posts(&fake, start), 0);
    }
}
