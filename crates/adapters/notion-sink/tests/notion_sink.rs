#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{
        AccountLabel, CollectBatch, CollectRecord, CurrentHoldings, DecimalText, HoldingLine,
        MarketCode, NewsItem, RecordInstant, RecordText, RecordUrl, SecretValue,
    };
    use application::{
        AccountSummary, CollectSink, LoadReport, RecordDate, RowCount, RunOutcome, RunRecord,
        SinkFailure, SinkTable, SinkTarget, TableCounts, TableLoad,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use notion_sink::{
        KEY_PROPERTY, NOTION_VERSION, NotionEndpoint, NotionPageId, NotionPages, NotionSink,
        NotionToken, PaceClock, PageIdError, REQUEST_INTERVAL, RequestPacer, TokenError,
        column_names,
    };
    use serde_json::Value;
    use testkit::{FakeCreateReply, FakeNotion, FakeNotionFault, FakeNotionRequest};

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
        NotionPages {
            data: NotionPageId::parse(DATA_PAGE).expect("data page"),
            test: NotionPageId::parse(TEST_PAGE).expect("test page"),
        }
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
        RecordText::new(String::from(value))
    }

    fn decimal(value: &str) -> DecimalText {
        DecimalText::new(String::from(value))
    }

    fn news(id: &str) -> CollectRecord {
        CollectRecord::News(NewsItem {
            source: text("연합뉴스"),
            id: text(id),
            published_at: RecordInstant::new(String::from("2026-12-15T09:00:00+09:00")),
            title: text(&format!("기사 {id}")),
            url: RecordUrl::new(format!("https://news.example/{id}")),
            symbols: vec![text("005930")],
        })
    }

    fn holding(symbol: &str, value: &str) -> HoldingLine {
        HoldingLine {
            name: text(&format!("종목 {symbol}")),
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
        }
    }

    fn current(account: &str, lines: Vec<HoldingLine>) -> CollectRecord {
        CollectRecord::CurrentHoldings(CurrentHoldings {
            as_of: RecordInstant::new(String::from("2026-12-15T15:40:00+09:00")),
            account: AccountLabel::new(String::from(account)),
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
            date: RecordDate::new(String::from("2026-12-15")),
            account: AccountLabel::new(String::from("계좌 1")),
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
            concentration: Some(text("주의, 쏠림")),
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
        assert_eq!(number("예수금(원)"), Some(serde_json::json!(0.0_f64)));
        assert_eq!(number("총자산(원)"), Some(Value::Null));
        assert_eq!(
            number("평가 손익(원)"),
            Some(serde_json::json!(-2500.0_f64))
        );
        assert_eq!(number("HHI"), Some(serde_json::json!(0.21_f64)));
        assert_eq!(
            row.properties.pointer("/쏠림 상태/select/name"),
            Some(&Value::String(String::from("주의  쏠림")))
        );
    }

    #[test]
    fn invalid_number_text_fails_that_row_without_a_request() {
        let fake = fake();
        let clock = Arc::new(VirtualClock::default());
        prepared(&fake, &clock);
        let before = fake.requests().len();
        let broken = current("계좌 1", vec![holding("005930", "12x")]);
        let report =
            block_on(sink(&fake, &clock).load_records(SinkTarget::Test, &batch(vec![broken])))
                .expect("load");
        assert_eq!(
            counts(&report, SinkTable::CurrentHoldings).failed,
            RowCount::new(1)
        );
        assert!(
            fake.requests()
                .iter()
                .skip(before)
                .all(|sent| sent.path != "/v1/pages")
        );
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
        for retry in 0..3 {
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
                "뉴스: 추가 2, 갱신 0, 건너뜀 3, 실패 1, 보관 0"
            )))
        );
    }
}
