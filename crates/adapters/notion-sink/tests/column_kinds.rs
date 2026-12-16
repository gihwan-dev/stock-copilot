#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{
        CollectBatch, CollectRecord, CollectSink, DisclosureItem, RecordInstant, RecordText,
        RecordUrl, RowCount, SecretValue, SinkFailure, SinkTable, SinkTarget, TableCounts,
    };
    use notion_sink::{
        CASH_PROPERTY, KEY_PROPERTY, LEGACY_CASH_PROPERTY, LEGACY_WEIGHT_PROPERTY, NotionEndpoint,
        NotionPageId, NotionPages, NotionSink, NotionToken, PaceClock, WEIGHT_PROPERTY,
        column_names, column_schema,
    };
    use serde_json::{Map, Value, json};
    use testkit::FakeNotion;

    const TOKEN: &str = "ntn_FAKEtoken0000MARKER1234567890abcdefXYZ";
    const DATA_PAGE: &str = "1111111111111111111111111111aaaa";
    const TEST_PAGE: &str = "2222222222222222222222222222bbbb";
    const SUMMARY: &str = "계좌 요약";
    const HOLDINGS: &str = "현재 보유";
    const DISCLOSURES: &str = "공시";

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

    fn current_schema(table: SinkTable) -> Map<String, Value> {
        column_names(table)
            .into_iter()
            .map(|name| {
                (
                    String::from(name),
                    column_schema(table, name).expect("kind"),
                )
            })
            .collect()
    }

    fn mistyped_summary() -> Value {
        let mut schema = current_schema(SinkTable::AccountSummaries);
        let cash = schema.remove(CASH_PROPERTY).expect("cash");
        let _legacy = schema.insert(String::from(LEGACY_CASH_PROPERTY), cash);
        let _replaced = schema.insert(String::from("환율"), json!({"rich_text": {}}));
        Value::Object(schema)
    }

    fn disclosure() -> CollectRecord {
        CollectRecord::Disclosure(DisclosureItem {
            source: RecordText::try_new(String::from("DART")).expect("source"),
            id: RecordText::try_new(String::from("d-1")).expect("id"),
            published_at: RecordInstant::try_new(String::from("2026-12-15T16:00:00+09:00"))
                .expect("instant"),
            company: RecordText::try_new(String::from("삼성전자")).expect("company"),
            symbol: None,
            title: RecordText::try_new(String::from("주요사항보고서")).expect("title"),
            url: RecordUrl::try_new(String::from("https://dart.fss.or.kr/d-1")).expect("url"),
        })
    }

    fn disclosure_counts(fake: &FakeNotion) -> TableCounts {
        let batch = CollectBatch::try_new(vec![disclosure()]).expect("batch");
        block_on(sink(fake).load_records(SinkTarget::Test, &batch))
            .expect("load")
            .tables
            .iter()
            .find(|row| row.table == SinkTable::Disclosures)
            .map(|row| row.counts)
            .expect("disclosures")
    }

    #[test]
    fn the_fake_refuses_a_value_whose_kind_differs_from_the_column() {
        let typed = fake();
        typed.add_database_with_schema(
            TEST_PAGE,
            DISCLOSURES,
            &Value::Object(current_schema(SinkTable::Disclosures)),
        );
        assert_eq!(disclosure_counts(&typed).added, RowCount::new(1));

        let mistyped = fake();
        let mut schema = current_schema(SinkTable::Disclosures);
        let _replaced = schema.insert(String::from("공시 시각"), json!({"rich_text": {}}));
        mistyped.add_database_with_schema(TEST_PAGE, DISCLOSURES, &Value::Object(schema));
        let counts = disclosure_counts(&mistyped);
        assert_eq!(counts.added, RowCount::new(0));
        assert_eq!(counts.failed, RowCount::new(1));
        assert_eq!(mistyped.active_rows(TEST_PAGE, DISCLOSURES).len(), 0);
    }

    #[test]
    fn a_column_of_another_kind_fails_only_its_table_before_any_column_change() {
        let fake = fake();
        fake.add_database_with_schema(TEST_PAGE, SUMMARY, &mistyped_summary());
        let prepared = block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("prepare");
        assert_eq!(
            prepared.unchecked.into_iter().collect::<Vec<_>>(),
            vec![(SinkTable::AccountSummaries, SinkFailure::ColumnTypeMismatch)]
        );
        assert!(prepared.unrenamed.is_empty());
        assert!(prepared.unadded.is_empty());
        assert_eq!(prepared.renamed, RowCount::new(0));
        assert_eq!(prepared.created, RowCount::new(7));
        let changed = fake
            .requests()
            .iter()
            .filter(|seen| {
                seen.verb != "GET"
                    && seen.path.starts_with("/v1/data_sources/")
                    && !seen.path.ends_with("/query")
            })
            .count();
        assert_eq!(changed, 0, "no column was renamed or added");
        assert_eq!(
            fake.database_schema(TEST_PAGE, SUMMARY).expect("schema"),
            mistyped_summary()
        );
    }

    #[test]
    fn the_holding_weight_column_is_renamed_once_and_keeps_its_values() {
        let fake = fake();
        let mut schema = current_schema(SinkTable::CurrentHoldings);
        let weight = schema.remove(WEIGHT_PROPERTY).expect("weight");
        let _legacy = schema.insert(String::from(LEGACY_WEIGHT_PROPERTY), weight);
        fake.add_database_with_schema(TEST_PAGE, HOLDINGS, &Value::Object(schema));
        fake.insert_row(
            TEST_PAGE,
            HOLDINGS,
            &json!({
                KEY_PROPERTY: {"title": [{"text": {"content": "계좌 1|KR|005930"}}]},
                LEGACY_WEIGHT_PROPERTY: {"number": 35.58_f64},
            }),
        );
        let first = block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("first");
        assert_eq!(first.renamed, RowCount::new(1));
        let renamed = fake.database_schema(TEST_PAGE, HOLDINGS).expect("schema");
        assert!(renamed.get(WEIGHT_PROPERTY).is_some(), "{renamed}");
        assert!(renamed.get(LEGACY_WEIGHT_PROPERTY).is_none(), "{renamed}");
        let rows = fake.active_rows(TEST_PAGE, HOLDINGS);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].properties[WEIGHT_PROPERTY],
            json!({"number": 35.58_f64})
        );
        let second = block_on(sink(&fake).prepare_tables(SinkTarget::Test)).expect("second");
        assert_eq!(second.renamed, RowCount::new(0));
        assert!(second.unchecked.is_empty());
    }
}
