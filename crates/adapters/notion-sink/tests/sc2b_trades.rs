#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{
        AccountLabel, BrokerText, CollectBatch, CollectRecord, CollectSink, DecimalText,
        DisclosureItem, LoadReport, MarketCode, RecordInstant, RecordText, RecordUrl, RowCount,
        SecretValue, SinkTable, SinkTarget, TableCounts, TradeCancel, TradeExecution, TradeSide,
    };
    use notion_sink::{
        KEY_PROPERTY, LEGACY_TRADE_TIME_PROPERTY, NotionEndpoint, NotionPageId, NotionPages,
        NotionSink, NotionToken, OutgoingText, PaceClock, TRADE_TIME_PROPERTY, TextShape,
        code_shape, column_names, label_shape, outgoing_texts,
    };
    use serde_json::{Map, Value, json};
    use testkit::{FakeNotion, FakeNotionFault, FakeNotionRequest, FakeTrash};

    const TOKEN: &str = "ntn_FAKEtoken0000MARKER1234567890abcdefXYZ";
    const DATA_PAGE: &str = "1111111111111111111111111111aaaa";
    const TEST_PAGE: &str = "2222222222222222222222222222bbbb";
    const TRADES: &str = "거래 내역";

    #[derive(Debug, Default)]
    struct VirtualClock {
        now: RwLock<Duration>,
    }

    impl PaceClock for VirtualClock {
        fn since_start(&self) -> Duration {
            *self.now.read().expect("clock")
        }

        fn sleep(&self, span: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let mut now = self.now.write().expect("clock");
            *now = now.saturating_add(span);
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

    fn sink(fake: &FakeNotion) -> NotionSink {
        let token = NotionToken::new(SecretValue::new(TOKEN.as_bytes().to_vec())).expect("token");
        let pace: Arc<dyn PaceClock> = Arc::new(VirtualClock::default());
        let pages = NotionPages::try_new(
            NotionPageId::parse(DATA_PAGE).expect("data page"),
            NotionPageId::parse(TEST_PAGE).expect("test page"),
        )
        .expect("pages");
        NotionSink::new(
            &NotionEndpoint::local(fake.port()).expect("endpoint"),
            &token,
            pages,
            pace,
        )
        .expect("sink")
    }

    fn text(value: &str) -> RecordText {
        RecordText::try_new(String::from(value)).expect("text")
    }

    fn decimal(value: &str) -> DecimalText {
        DecimalText::try_new(String::from(value)).expect("decimal")
    }

    fn instant(value: &str) -> RecordInstant {
        RecordInstant::try_new(String::from(value)).expect("instant")
    }

    fn account() -> AccountLabel {
        AccountLabel::try_new(String::from("계좌 1")).expect("label")
    }

    fn trade(id: &str) -> CollectRecord {
        CollectRecord::Transaction(TradeExecution {
            execution_id: text(id),
            processed_at: instant("2026-12-15T06:10:00+09:00"),
            account: account(),
            name: BrokerText::try_new(String::from("삼성전자")).expect("name"),
            symbol: text("005930"),
            market: MarketCode::Kr,
            side: TradeSide::Buy,
            quantity: decimal("1"),
            price: decimal("70000"),
            amount: decimal("70000"),
            fee_tax: None,
            currency: None,
        })
    }

    fn cancel(id: &str) -> CollectRecord {
        CollectRecord::TransactionCancel(TradeCancel {
            account: account(),
            execution_id: text(id),
        })
    }

    fn disclosure(id: &str, published: &str) -> CollectRecord {
        CollectRecord::Disclosure(DisclosureItem {
            source: text("DART"),
            id: text(id),
            published_at: instant(published),
            company: text("삼성전자"),
            symbol: Some(text("005930")),
            title: text("주요사항보고서"),
            url: RecordUrl::try_new(format!("https://dart.fss.or.kr/{id}")).expect("url"),
        })
    }

    fn load(fake: &FakeNotion, records: Vec<CollectRecord>) -> LoadReport {
        let batch = CollectBatch::try_new(records).expect("batch");
        block_on(sink(fake).load_records(SinkTarget::Test, &batch)).expect("load")
    }

    fn counts(report: &LoadReport, table: SinkTable) -> TableCounts {
        report
            .tables
            .iter()
            .find(|row| row.table == table)
            .map(|row| row.counts)
            .expect("table row")
    }

    fn legacy_trade_schema() -> Value {
        let mut schema = Map::new();
        for name in column_names(SinkTable::Transactions) {
            let shown = if name == TRADE_TIME_PROPERTY {
                LEGACY_TRADE_TIME_PROPERTY
            } else {
                name
            };
            let kind = if name == KEY_PROPERTY {
                json!({"title": {}})
            } else {
                json!({"rich_text": {}})
            };
            schema.insert(String::from(shown), kind);
        }
        Value::Object(schema)
    }

    fn legacy_row(id: &str) -> Value {
        json!({
            KEY_PROPERTY: {"title": [{"text": {"content": format!("계좌 1|{id}")}}]},
            LEGACY_TRADE_TIME_PROPERTY: {"date": {"start": "2026-12-01T06:10:00+09:00"}},
        })
    }

    fn is_rename(seen: &FakeNotionRequest) -> bool {
        seen.verb != "GET"
            && seen.path.starts_with("/v1/data_sources/")
            && !seen.path.ends_with("/query")
    }

    fn renames_sent(fake: &FakeNotion) -> usize {
        fake.requests()
            .iter()
            .filter(|seen| is_rename(seen))
            .count()
    }

    fn first_rename_number(probe: &FakeNotion) -> usize {
        probe
            .requests()
            .iter()
            .position(is_rename)
            .expect("rename")
            .saturating_add(1)
    }

    #[test]
    fn notion_init_renames_the_legacy_trade_time_column_once() {
        let fake = fake();
        fake.add_database_with_schema(TEST_PAGE, TRADES, &legacy_trade_schema());
        fake.insert_row(TEST_PAGE, TRADES, &legacy_row("old-1"));

        let first = block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("first");
        assert_eq!(first.created, RowCount::new(7));
        assert_eq!(first.existing, RowCount::new(1));
        assert_eq!(first.renamed, RowCount::new(1));
        assert_eq!(renames_sent(&fake), 1);
        let schema = fake.database_schema(TEST_PAGE, TRADES).expect("schema");
        assert!(schema.get(TRADE_TIME_PROPERTY).is_some(), "{schema}");
        assert!(schema.get(LEGACY_TRADE_TIME_PROPERTY).is_none(), "{schema}");
        let kept = fake.active_rows(TEST_PAGE, TRADES);
        assert_eq!(kept.len(), 1);
        assert_eq!(
            kept[0].properties[TRADE_TIME_PROPERTY]["date"]["start"],
            "2026-12-01T06:10:00+09:00"
        );

        let second = block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("second");
        assert_eq!(second.created, RowCount::new(0));
        assert_eq!(second.existing, RowCount::new(8));
        assert_eq!(second.renamed, RowCount::new(0));
        assert_eq!(renames_sent(&fake), 1);

        let report = load(&fake, vec![trade("new-1")]);
        assert_eq!(
            counts(&report, SinkTable::Transactions).added,
            RowCount::new(1)
        );
        assert_eq!(
            counts(&report, SinkTable::Transactions).failed,
            RowCount::new(0)
        );
    }

    #[test]
    fn freshly_created_trade_tables_use_the_settlement_processing_time_column() {
        let fake = fake();
        let made = block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("prepare");
        assert_eq!(made.renamed, RowCount::new(0));
        assert_eq!(renames_sent(&fake), 0);
        assert!(column_names(SinkTable::Transactions).contains(&TRADE_TIME_PROPERTY));
        assert!(!column_names(SinkTable::Transactions).contains(&LEGACY_TRADE_TIME_PROPERTY));
        load(&fake, vec![trade("t-1")]);
        let rows = fake.active_rows(TEST_PAGE, TRADES);
        assert_eq!(
            rows[0].properties[TRADE_TIME_PROPERTY]["date"]["start"],
            "2026-12-15T06:10:00+09:00"
        );
        assert!(rows[0].properties.get(LEGACY_TRADE_TIME_PROPERTY).is_none());
    }

    #[test]
    fn cancelled_trades_are_archived_once_and_never_on_failure_paths() {
        let fake = fake();
        block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("prepare");
        load(&fake, vec![trade("a"), trade("b"), trade("c")]);
        assert_eq!(fake.active_rows(TEST_PAGE, TRADES).len(), 3);

        let report = load(
            &fake,
            vec![trade("b"), cancel("a"), cancel("b"), cancel("never-loaded")],
        );
        let table = counts(&report, SinkTable::Transactions);
        assert_eq!(table.archived, RowCount::new(1));
        assert_eq!(table.failed, RowCount::new(0));
        let active: Vec<String> = fake
            .active_rows(TEST_PAGE, TRADES)
            .into_iter()
            .map(|row| row.key)
            .collect();
        assert_eq!(active, vec!["계좌 1|b", "계좌 1|c"]);

        let again = load(&fake, vec![cancel("a")]);
        let repeated = counts(&again, SinkTable::Transactions);
        assert_eq!(repeated.archived, RowCount::new(0));
        assert_eq!(repeated.added, RowCount::new(0));
        assert_eq!(fake.active_rows(TEST_PAGE, TRADES).len(), 2);
        assert_eq!(
            fake.rows(TEST_PAGE, TRADES)
                .iter()
                .filter(|row| row.trashed == FakeTrash::Trashed)
                .count(),
            1
        );
    }

    #[test]
    fn midnight_disclosure_times_are_sent_as_dates_only() {
        let fake = fake();
        block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("prepare");
        load(
            &fake,
            vec![
                disclosure("d-midnight", "2026-12-15T00:00:00+09:00"),
                disclosure("d-real", "2026-12-15T16:00:00+09:00"),
                disclosure("d-fraction", "2026-12-14T00:00:00.000+09:00"),
            ],
        );
        let rows = fake.active_rows(TEST_PAGE, "공시");
        let start = |key: &str| {
            rows.iter()
                .find(|row| row.key == key)
                .map(|row| row.properties["공시 시각"]["date"]["start"].clone())
                .expect("row")
        };
        assert_eq!(start("DART|d-midnight"), "2026-12-15");
        assert_eq!(start("DART|d-real"), "2026-12-15T16:00:00+09:00");
        assert_eq!(start("DART|d-fraction"), "2026-12-14");
    }

    fn shape_of(texts: &[OutgoingText], wanted: &str) -> Vec<TextShape> {
        texts
            .iter()
            .filter(|found| found.text == wanted)
            .map(|found| found.shape)
            .collect()
    }

    #[test]
    fn outgoing_texts_cover_keys_and_every_property_value_with_their_shape() {
        let texts = outgoing_texts(&trade("exec-9"));
        assert_eq!(
            shape_of(&texts, "계좌 1|exec-9"),
            vec![TextShape::Structured, TextShape::Structured],
            "{texts:?}"
        );
        assert_eq!(
            shape_of(&texts, TRADE_TIME_PROPERTY),
            vec![TextShape::Structured]
        );
        assert_eq!(
            shape_of(&texts, "70000.0"),
            vec![TextShape::Structured, TextShape::Structured]
        );
        assert_eq!(shape_of(&texts, "exec-9"), vec![TextShape::Structured]);
        assert_eq!(shape_of(&texts, "005930"), vec![TextShape::Structured]);
        assert_eq!(shape_of(&texts, "삼성전자"), vec![TextShape::Free]);
        assert_eq!(shape_of(&texts, "계좌 1"), vec![TextShape::Structured]);

        let filed = outgoing_texts(&disclosure("d-9", "2026-12-15T16:00:00+09:00"));
        assert_eq!(shape_of(&filed, "삼성전자"), vec![TextShape::Free]);
        assert_eq!(shape_of(&filed, "주요사항보고서"), vec![TextShape::Free]);
        assert_eq!(shape_of(&filed, "d-9"), vec![TextShape::Structured]);
        assert_eq!(shape_of(&filed, "005930"), vec![TextShape::Structured]);
        assert_eq!(
            shape_of(&filed, "https://dart.fss.or.kr/d-9"),
            vec![TextShape::Structured]
        );

        let cancelled = outgoing_texts(&cancel("exec-9"));
        assert_eq!(
            shape_of(&cancelled, "계좌 1|exec-9"),
            vec![TextShape::Structured]
        );
        assert_eq!(shape_of(&cancelled, "exec-9"), vec![TextShape::Structured]);
    }

    fn trade_as(name: &str, label: &str) -> CollectRecord {
        CollectRecord::Transaction(TradeExecution {
            execution_id: text("exec-7"),
            processed_at: instant("2026-12-15T06:10:00+09:00"),
            account: AccountLabel::try_new(String::from(label)).expect("label"),
            name: BrokerText::try_new(String::from(name)).expect("name"),
            symbol: text("005930"),
            market: MarketCode::Kr,
            side: TradeSide::Buy,
            quantity: decimal("1"),
            price: decimal("70000"),
            amount: decimal("70000"),
            fee_tax: None,
            currency: None,
        })
    }

    #[test]
    fn trade_names_and_account_labels_are_structured_only_in_their_own_form() {
        assert_eq!(code_shape("005930", "005930"), TextShape::Structured);
        assert_eq!(code_shape("AAPL", "AAPL"), TextShape::Structured);
        assert_eq!(code_shape("017731", "005930"), TextShape::Free);
        assert_eq!(code_shape("메모 끝 37731", "005930"), TextShape::Free);
        assert_eq!(
            code_shape("98/7654/37/731", "98/7654/37/731"),
            TextShape::Free
        );
        assert_eq!(label_shape("계좌 1"), TextShape::Structured);
        assert_eq!(label_shape("계좌 120"), TextShape::Structured);
        for written in [
            "끝 37731",
            "계좌 7731",
            "계좌 01",
            "계좌 1 끝 7731",
            "계좌1",
        ] {
            assert_eq!(label_shape(written), TextShape::Free, "{written}");
        }

        let coded = outgoing_texts(&trade_as("005930", "계좌 1"));
        assert_eq!(
            shape_of(&coded, "005930"),
            vec![TextShape::Structured, TextShape::Structured]
        );
        let written = outgoing_texts(&trade_as("메모 끝 37731", "끝 37731"));
        assert_eq!(shape_of(&written, "메모 끝 37731"), vec![TextShape::Free]);
        assert_eq!(shape_of(&written, "끝 37731"), vec![TextShape::Free]);
        let cancelled = outgoing_texts(&CollectRecord::TransactionCancel(TradeCancel {
            account: AccountLabel::try_new(String::from("끝 37731")).expect("label"),
            execution_id: text("exec-7"),
        }));
        assert_eq!(shape_of(&cancelled, "끝 37731"), vec![TextShape::Free]);
    }

    fn encoded_legacy_schema() -> Value {
        let mut schema = legacy_trade_schema();
        schema[LEGACY_TRADE_TIME_PROPERTY] = json!({"id": "fk%5EY", "rich_text": {}});
        schema
    }

    fn rename_bodies(fake: &FakeNotion) -> Vec<Value> {
        fake.requests()
            .iter()
            .filter(|seen| {
                seen.verb != "GET"
                    && seen.path.starts_with("/v1/data_sources/")
                    && !seen.path.ends_with("/query")
            })
            .map(|seen| serde_json::from_str(&seen.body).expect("json body"))
            .collect()
    }

    #[test]
    fn renaming_names_the_existing_column_by_its_name_not_its_encoded_id() {
        let fake = fake();
        fake.add_database_with_schema(TEST_PAGE, TRADES, &encoded_legacy_schema());
        block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("prepare");
        let bodies = rename_bodies(&fake);
        assert_eq!(bodies.len(), 1, "{bodies:?}");
        let properties = bodies[0]["properties"].as_object().expect("properties");
        let keys: Vec<&String> = properties.keys().collect();
        assert_eq!(keys, vec![LEGACY_TRADE_TIME_PROPERTY], "{bodies:?}");
        assert_eq!(
            properties[LEGACY_TRADE_TIME_PROPERTY],
            json!({"name": TRADE_TIME_PROPERTY})
        );
        assert!(!bodies[0].to_string().contains("fk%5EY"), "{bodies:?}");
    }

    #[test]
    fn loading_into_a_legacy_trade_table_renames_its_column_first_and_only_once() {
        let fake = fake();
        fake.add_database_with_schema(TEST_PAGE, TRADES, &encoded_legacy_schema());
        fake.insert_row(TEST_PAGE, TRADES, &legacy_row("old-1"));
        let first = load(&fake, vec![trade("new-1")]);
        assert_eq!(
            counts(&first, SinkTable::Transactions).added,
            RowCount::new(1)
        );
        assert_eq!(
            counts(&first, SinkTable::Transactions).failed,
            RowCount::new(0)
        );
        assert_eq!(rename_bodies(&fake).len(), 1);
        let schema = fake.database_schema(TEST_PAGE, TRADES).expect("schema");
        assert!(schema.get(TRADE_TIME_PROPERTY).is_some(), "{schema}");
        assert!(schema.get(LEGACY_TRADE_TIME_PROPERTY).is_none(), "{schema}");
        let rows = fake.active_rows(TEST_PAGE, TRADES);
        assert_eq!(rows.len(), 2);
        for row in &rows {
            assert!(row.properties.get(TRADE_TIME_PROPERTY).is_some(), "{row:?}");
        }
        let again = load(&fake, vec![trade("new-1")]);
        assert_eq!(
            counts(&again, SinkTable::Transactions).failed,
            RowCount::new(0)
        );
        assert_eq!(rename_bodies(&fake).len(), 1);
    }

    fn both_columns_schema() -> Value {
        let mut schema = legacy_trade_schema();
        schema[TRADE_TIME_PROPERTY] = json!({"rich_text": {}});
        schema
    }

    #[test]
    fn an_existing_new_column_is_never_patched_and_loads_use_it() {
        let fake = fake();
        fake.add_database_with_schema(TEST_PAGE, TRADES, &both_columns_schema());
        fake.insert_row(TEST_PAGE, TRADES, &legacy_row("old-1"));
        let prepared = block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("prepare");
        assert_eq!(prepared.renamed, RowCount::new(0));
        let report = load(&fake, vec![trade("new-1")]);
        assert_eq!(
            counts(&report, SinkTable::Transactions).failed,
            RowCount::new(0)
        );
        assert_eq!(rename_bodies(&fake).len(), 0);
        let schema = fake.database_schema(TEST_PAGE, TRADES).expect("schema");
        assert!(schema.get(TRADE_TIME_PROPERTY).is_some(), "{schema}");
        assert!(schema.get(LEGACY_TRADE_TIME_PROPERTY).is_some(), "{schema}");
        let rows = fake.active_rows(TEST_PAGE, TRADES);
        let added = rows
            .iter()
            .find(|row| row.key == "계좌 1|new-1")
            .expect("new row");
        assert_eq!(
            added.properties[TRADE_TIME_PROPERTY]["date"]["start"],
            "2026-12-15T06:10:00+09:00"
        );
        assert!(added.properties.get(LEGACY_TRADE_TIME_PROPERTY).is_none());
        let kept = rows
            .iter()
            .find(|row| row.key == "계좌 1|old-1")
            .expect("old row");
        assert_eq!(
            kept.properties[LEGACY_TRADE_TIME_PROPERTY]["date"]["start"],
            "2026-12-01T06:10:00+09:00"
        );
    }

    fn rename_request_number() -> usize {
        let probe = fake();
        probe.add_database_with_schema(TEST_PAGE, TRADES, &legacy_trade_schema());
        block_on(sink(&probe).prepare_tables(SinkTarget::Test)).expect("probe");
        first_rename_number(&probe)
    }

    #[test]
    fn a_rename_that_keeps_failing_is_finished_by_the_next_run() {
        let number = rename_request_number();
        let fake = fake();
        fake.add_database_with_schema(TEST_PAGE, TRADES, &legacy_trade_schema());
        fake.insert_row(TEST_PAGE, TRADES, &legacy_row("old-1"));
        for attempt in 0..3 {
            fake.inject(number + attempt, FakeNotionFault::Status(503));
        }
        let failed = block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("prepare");
        assert_eq!(
            failed.unrenamed.keys().copied().collect::<Vec<SinkTable>>(),
            vec![SinkTable::Transactions]
        );
        assert_eq!(failed.renamed, RowCount::new(0));
        let untouched = fake.database_schema(TEST_PAGE, TRADES).expect("schema");
        assert!(
            untouched.get(LEGACY_TRADE_TIME_PROPERTY).is_some(),
            "{untouched}"
        );
        assert!(untouched.get(TRADE_TIME_PROPERTY).is_none(), "{untouched}");

        let again = block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("again");
        assert_eq!(again.renamed, RowCount::new(1));
        let schema = fake.database_schema(TEST_PAGE, TRADES).expect("schema");
        assert!(schema.get(TRADE_TIME_PROPERTY).is_some(), "{schema}");
        assert!(schema.get(LEGACY_TRADE_TIME_PROPERTY).is_none(), "{schema}");
        let kept = fake.active_rows(TEST_PAGE, TRADES);
        assert_eq!(
            kept[0].properties[TRADE_TIME_PROPERTY]["date"]["start"],
            "2026-12-01T06:10:00+09:00"
        );
        let report = load(&fake, vec![trade("new-1")]);
        assert_eq!(
            counts(&report, SinkTable::Transactions).failed,
            RowCount::new(0)
        );
    }

    fn column_lookups(sent: &[FakeNotionRequest]) -> usize {
        sent.iter()
            .filter(|seen| {
                seen.verb == "GET"
                    && seen.path.starts_with("/v1/data_sources/")
                    && !seen.path.ends_with("/query")
            })
            .count()
    }

    fn legacy_trades_and_disclosures(fake: &FakeNotion) {
        fake.add_database_with_schema(TEST_PAGE, TRADES, &legacy_trade_schema());
        fake.add_database(TEST_PAGE, &SinkTable::Disclosures.to_string());
    }

    fn mixed_batch() -> CollectBatch {
        CollectBatch::try_new(vec![
            trade("t-1"),
            disclosure("d-1", "2026-12-15T16:00:00+09:00"),
        ])
        .expect("batch")
    }

    #[test]
    fn a_failed_rename_fails_only_the_trade_table_load() {
        let probe = fake();
        legacy_trades_and_disclosures(&probe);
        block_on(sink(&probe).load_records(SinkTarget::Test, &mixed_batch())).expect("probe");
        let number = first_rename_number(&probe);

        let fake = fake();
        legacy_trades_and_disclosures(&fake);
        for attempt in 0..3 {
            fake.inject(number + attempt, FakeNotionFault::Status(503));
        }
        let report = block_on(sink(&fake).load_records(SinkTarget::Test, &mixed_batch()))
            .expect("other tables still load");
        let trades = counts(&report, SinkTable::Transactions);
        assert_eq!(trades.failed, RowCount::new(1));
        assert_eq!(trades.added, RowCount::new(0));
        let filed = counts(&report, SinkTable::Disclosures);
        assert_eq!(filed.added, RowCount::new(1));
        assert_eq!(filed.failed, RowCount::new(0));
        assert_eq!(fake.active_rows(TEST_PAGE, TRADES).len(), 0);
        let schema = fake.database_schema(TEST_PAGE, TRADES).expect("schema");
        assert!(schema.get(LEGACY_TRADE_TIME_PROPERTY).is_some(), "{schema}");
    }

    #[test]
    fn loading_after_prepare_does_not_look_up_columns_again() {
        let fake = fake();
        fake.add_database_with_schema(TEST_PAGE, TRADES, &legacy_trade_schema());
        let shared = sink(&fake);
        let prepared = block_on(shared.prepare_tables(SinkTarget::Test)).expect("prepare");
        assert_eq!(prepared.renamed, RowCount::new(1));
        let before = fake.requests().len();
        let batch = CollectBatch::try_new(vec![trade("t-1")]).expect("batch");
        let report = block_on(shared.load_records(SinkTarget::Test, &batch)).expect("load");
        assert_eq!(
            counts(&report, SinkTable::Transactions).added,
            RowCount::new(1)
        );
        let during_load: Vec<FakeNotionRequest> =
            fake.requests().into_iter().skip(before).collect();
        assert_eq!(column_lookups(&during_load), 0, "{during_load:?}");

        let fresh = load(&fake, vec![trade("t-2")]);
        assert_eq!(
            counts(&fresh, SinkTable::Transactions).added,
            RowCount::new(1)
        );
    }

    fn create_number(probe: &FakeNotion, title: &str) -> usize {
        probe
            .requests()
            .iter()
            .position(|seen| seen.path == "/v1/databases" && seen.body.contains(title))
            .expect("create")
            .saturating_add(1)
    }

    #[test]
    fn a_table_that_cannot_be_made_fails_only_its_own_load() {
        let probe = fake();
        block_on(sink(&probe).prepare_tables(SinkTarget::Test)).expect("probe");
        let number = create_number(&probe, "뉴스");

        let fake = fake();
        fake.inject(number, FakeNotionFault::Status(400));
        let shared = sink(&fake);
        let prepared = block_on(shared.prepare_tables(SinkTarget::Test)).expect("prepare");
        assert_eq!(prepared.created, RowCount::new(7));
        assert_eq!(
            prepared
                .uncreated
                .keys()
                .copied()
                .collect::<Vec<SinkTable>>(),
            vec![SinkTable::News]
        );
        assert_eq!(fake.database_titles(TEST_PAGE).len(), 7);

        let news = CollectRecord::News(application::NewsItem {
            source: text("연합뉴스"),
            id: text("n1"),
            published_at: instant("2026-12-15T09:00:00+09:00"),
            title: text("제목"),
            url: RecordUrl::try_new(String::from("https://news.example/n1")).expect("url"),
            symbols: Vec::new(),
        });
        let batch =
            CollectBatch::try_new(vec![news, disclosure("d-1", "2026-12-15T16:00:00+09:00")])
                .expect("batch");
        let report = block_on(shared.load_records(SinkTarget::Test, &batch)).expect("load");
        assert_eq!(counts(&report, SinkTable::News).failed, RowCount::new(1));
        assert_eq!(
            counts(&report, SinkTable::Disclosures).added,
            RowCount::new(1)
        );

        let unprepared = block_on(sink(&fake).load_records(SinkTarget::Test, &batch));
        assert_eq!(unprepared, Err(application::SinkFailure::TablesMissing));
    }
}
