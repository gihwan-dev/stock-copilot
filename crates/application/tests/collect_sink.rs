#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::RwLock;
    use std::task::{Context, Poll, Waker};

    use application::{
        AccountLabel, AccountLabelError, BatchError, BrokerText, Clock, CollectBatch,
        CollectRecord, CollectSink, CurrentHoldings, DecimalText, LoadReport, PreparedTables,
        RecordDate, RecordInstant, RecordText, RecordUrl, RecordValueError, RowCount, RunLogged,
        RunOutcome, RunRecord, SinkFailure, SinkTable, SinkTarget, TableCounts, TableLoad,
        TableWriteMode, load_collected,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut pinned = Box::pin(future);
        let mut context = Context::from_waker(Waker::noop());
        loop {
            match pinned.as_mut().poll(&mut context) {
                Poll::Ready(output) => return output,
                Poll::Pending => {}
            }
        }
    }

    struct FixedClock;

    fn moment() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_797_292_800),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("time")
    }

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            moment()
        }
    }

    struct ScriptedSink {
        load: Result<LoadReport, SinkFailure>,
        run_log: Result<RunLogged, SinkFailure>,
        runs: RwLock<Vec<(SinkTarget, RunRecord)>>,
    }

    impl CollectSink for ScriptedSink {
        fn prepare_tables(
            &self,
            _target: SinkTarget,
        ) -> impl Future<Output = Result<PreparedTables, SinkFailure>> + Send {
            std::future::ready(Err(SinkFailure::Rejected))
        }

        fn load_records(
            &self,
            _target: SinkTarget,
            _batch: &CollectBatch,
        ) -> impl Future<Output = Result<LoadReport, SinkFailure>> + Send {
            std::future::ready(self.load.clone())
        }

        fn record_run(
            &self,
            target: SinkTarget,
            run: &RunRecord,
        ) -> impl Future<Output = Result<RunLogged, SinkFailure>> + Send {
            self.runs.write().expect("runs").push((target, run.clone()));
            std::future::ready(self.run_log)
        }
    }

    fn counts(added: usize, failed: usize) -> TableCounts {
        TableCounts {
            added: RowCount::new(added),
            failed: RowCount::new(failed),
            ..TableCounts::default()
        }
    }

    fn report(rows: &[(SinkTable, TableCounts)]) -> LoadReport {
        LoadReport {
            tables: rows
                .iter()
                .map(|(table, counts)| TableLoad {
                    table: *table,
                    counts: *counts,
                })
                .collect(),
        }
    }

    fn sink(
        load: Result<LoadReport, SinkFailure>,
        run_log: Result<RunLogged, SinkFailure>,
    ) -> ScriptedSink {
        ScriptedSink {
            load,
            run_log,
            runs: RwLock::new(Vec::new()),
        }
    }

    fn empty_batch() -> CollectBatch {
        CollectBatch::try_new(Vec::new()).expect("batch")
    }

    #[test]
    fn every_load_writes_one_run_record_with_clock_time_and_outcome() {
        let cases = [
            (
                Ok(report(&[(SinkTable::News, counts(2, 0))])),
                RunOutcome::Succeeded,
            ),
            (
                Ok(report(&[
                    (SinkTable::News, counts(2, 0)),
                    (SinkTable::Disclosures, counts(0, 1)),
                ])),
                RunOutcome::PartiallyFailed,
            ),
            (Err(SinkFailure::TablesMissing), RunOutcome::Failed),
        ];
        for (load, expected) in cases {
            let scripted = sink(load.clone(), Ok(RunLogged));
            let outcome = block_on(load_collected(
                &scripted,
                &FixedClock,
                SinkTarget::Test,
                &empty_batch(),
            ));
            assert_eq!(outcome.load, load);
            assert_eq!(outcome.run_log, Ok(RunLogged));
            let runs = scripted.runs.read().expect("runs").clone();
            assert_eq!(runs.len(), 1);
            let (target, run) = runs.first().expect("run");
            assert_eq!(*target, SinkTarget::Test);
            assert_eq!(run.at, moment());
            assert_eq!(run.outcome, expected);
            let expected_report = match &load {
                Ok(loaded) => loaded.clone(),
                Err(_failure) => LoadReport::default(),
            };
            assert_eq!(run.report, expected_report);
        }
    }

    #[test]
    fn run_log_failures_are_returned_separately() {
        let scripted = sink(Ok(LoadReport::default()), Err(SinkFailure::RateLimited));
        let outcome = block_on(load_collected(
            &scripted,
            &FixedClock,
            SinkTarget::Data,
            &empty_batch(),
        ));
        assert_eq!(outcome.load, Ok(LoadReport::default()));
        assert_eq!(outcome.run_log, Err(SinkFailure::RateLimited));
    }

    #[test]
    fn totals_add_every_table() {
        let total = report(&[
            (SinkTable::News, counts(2, 1)),
            (SinkTable::DailyPrices, counts(3, 0)),
        ])
        .totals();
        assert_eq!(total.added, RowCount::new(5));
        assert_eq!(total.failed, RowCount::new(1));
        assert_eq!(total.skipped, RowCount::new(0));
        assert_eq!(
            RowCount::new(usize::MAX).plus_one(),
            RowCount::new(usize::MAX)
        );
    }

    fn holdings(account: &str) -> CollectRecord {
        CollectRecord::CurrentHoldings(CurrentHoldings {
            as_of: RecordInstant::try_new(String::from("2026-12-15T15:40:00+09:00"))
                .expect("instant"),
            account: AccountLabel::try_new(String::from(account)).expect("label"),
            holdings: Vec::new(),
        })
    }

    #[test]
    fn account_labels_reject_account_number_shapes_and_reserved_separators() {
        for refused in [
            "9876-5432-1010",
            "9876 5432 1010",
            "98765-43210",
            "123.456",
            "12/34_56",
            "계좌 123456",
            "１２３４５６",
            "a1b2c3d4e5f6",
        ] {
            assert_eq!(
                AccountLabel::try_new(String::from(refused)),
                Err(AccountLabelError::AccountNumberLike),
                "{refused}"
            );
        }
        for refused in ["계좌,1", "계좌|1"] {
            assert_eq!(
                AccountLabel::try_new(String::from(refused)),
                Err(AccountLabelError::ReservedSeparator),
                "{refused}"
            );
        }
        assert_eq!(
            AccountLabel::try_new(String::from("  ")),
            Err(AccountLabelError::Empty)
        );
        assert_eq!(
            AccountLabel::try_new("가".repeat(101)),
            Err(AccountLabelError::TooLong)
        );
        for accepted in ["계좌 1", "연금 2024", "ISA-12345"] {
            assert_eq!(
                AccountLabel::try_new(String::from(accepted))
                    .expect(accepted)
                    .as_str(),
                accepted
            );
        }
    }

    #[test]
    fn account_labels_reject_spacing_and_combining_letters() {
        for refused in [
            " 계좌 1",
            "계좌 1 ",
            "계좌  1",
            "계좌\t1",
            "계좌\u{00A0}1",
            "계좌\u{3000}1",
            "계좌\u{200B}1",
            "\u{1100}\u{1161}\u{11A8} 1",
            "cafe\u{0301} 1",
            "계좌\u{AD}1",
            "계좌·1",
            "계좌\u{30FB}1",
            "계좌 Ａ",
            "계좌\u{202E}1",
            "계좌\u{2066}1",
        ] {
            assert_eq!(
                AccountLabel::try_new(String::from(refused)),
                Err(AccountLabelError::Unnormalized),
                "{refused:?}"
            );
        }
        for accepted in ["각 1", "café 1", "계좌 1", "연금 계좌"] {
            assert_eq!(
                AccountLabel::try_new(String::from(accepted))
                    .expect(accepted)
                    .as_str(),
                accepted
            );
        }
    }

    #[test]
    fn broker_text_rejects_ten_digit_runs_after_separators() {
        for refused in [
            "계좌 9876-5432-1010",
            "9876 5432 1010",
            "1234.5678/90",
            "１２３４５６７８９０",
            "123_456_7890",
            "123\u{2010}45\u{2010}678901",
            "123\u{2013}45\u{2013}678901",
            "123\u{2212}45\u{2212}678901",
            "123\u{FF0D}45\u{FF0D}678901",
            "９８７６－５４３－２１０１",
            "(123)45-678901",
            "123:45:678901",
            "123,45,678901",
            "123·45·678901",
            "1234\u{200B}567890",
            "1234\u{AD}567890",
        ] {
            assert_eq!(
                BrokerText::try_new(String::from(refused)),
                Err(RecordValueError::AccountNumberLike),
                "{refused}"
            );
        }
        for accepted in [
            "KODEX 200",
            "TIGER 25-08 회사채",
            "2026-12-15",
            "TIGER 미국S&P500",
            "ACE 26-12 회사채(AA-이상)",
            "KODEX 200선물인버스2X",
            "삼성전자 1우B",
            "123456789",
            "12345a67890",
            "반도체",
        ] {
            assert_eq!(
                BrokerText::try_new(String::from(accepted))
                    .expect(accepted)
                    .as_str(),
                accepted
            );
        }
        assert_eq!(
            BrokerText::try_new(String::from(" ")),
            Err(RecordValueError::Empty)
        );
    }

    #[test]
    fn record_values_validate_in_their_constructors() {
        assert_eq!(
            RecordText::try_new(String::from(" \n")),
            Err(RecordValueError::Empty)
        );
        assert_eq!(
            RecordText::try_new("가".repeat(2001)),
            Err(RecordValueError::TooLong)
        );
        assert_eq!(
            RecordText::try_new("가".repeat(2000))
                .expect("2000 chars")
                .as_str()
                .chars()
                .count(),
            2000
        );
        for (value, expected) in [
            ("1", None),
            ("-0.25", None),
            ("123456789012345", None),
            ("0.000123456789012345", None),
            ("1234567890123456", Some(RecordValueError::TooPrecise)),
            ("1.", Some(RecordValueError::InvalidDecimal)),
            (".5", Some(RecordValueError::InvalidDecimal)),
            ("1e5", Some(RecordValueError::InvalidDecimal)),
            ("+1", Some(RecordValueError::InvalidDecimal)),
            ("1,000", Some(RecordValueError::InvalidDecimal)),
            ("", Some(RecordValueError::InvalidDecimal)),
        ] {
            assert_eq!(
                DecimalText::try_new(String::from(value)).err(),
                expected,
                "{value}"
            );
        }
    }

    #[test]
    fn dates_and_instants_must_exist_on_the_calendar() {
        for value in ["2026-02-28", "2024-02-29", "2000-02-29", "0001-01-01"] {
            RecordDate::try_new(String::from(value)).expect(value);
        }
        for value in [
            "2026-02-31",
            "2026-02-29",
            "1900-02-29",
            "2026-04-31",
            "2026-13-01",
            "2026-00-10",
            "0000-01-01",
            "2026-1-01",
            "2026/01/01",
            "2026-01-01-01",
        ] {
            assert_eq!(
                RecordDate::try_new(String::from(value)),
                Err(RecordValueError::InvalidDate),
                "{value}"
            );
        }
        for value in [
            "2026-12-15T09:00:00+09:00",
            "2026-12-15T00:00:00Z",
            "2024-02-29T23:59:59.123-05:00",
        ] {
            RecordInstant::try_new(String::from(value)).expect(value);
        }
        for value in [
            "2026-02-31T09:00:00+09:00",
            "2026-12-15T24:00:00Z",
            "2026-12-15T09:60:00Z",
            "2026-12-15T09:00:00",
            "2026-12-15 09:00:00Z",
            "2026-12-15T09:00:00.Z",
            "2026-12-15T09:00:00+9:00",
            "2026-12-15T09:00Z",
        ] {
            assert_eq!(
                RecordInstant::try_new(String::from(value)),
                Err(RecordValueError::InvalidInstant),
                "{value}"
            );
        }
    }

    #[test]
    fn urls_must_be_absolute_http_addresses() {
        for value in ["https://news.example/a?b=1", "http://dart.example"] {
            RecordUrl::try_new(String::from(value)).expect(value);
        }
        for value in [
            "ftp://news.example/a",
            "https://",
            "https:///path",
            "//news.example/a",
            "news.example/a",
            "https://news.example/a b",
            "javascript:alert(1)",
        ] {
            assert_eq!(
                RecordUrl::try_new(String::from(value)),
                Err(RecordValueError::InvalidUrl),
                "{value}"
            );
        }
    }

    #[test]
    fn a_batch_holds_at_most_one_current_holdings_record_per_account() {
        assert_eq!(
            CollectBatch::try_new(vec![holdings("계좌 1"), holdings("계좌 1")]),
            Err(BatchError::DuplicateCurrentHoldings)
        );
        let batch = CollectBatch::try_new(vec![holdings("계좌 1"), holdings("계좌 2")])
            .expect("two accounts");
        assert_eq!(batch.as_records().len(), 2);
        assert_eq!(
            batch.as_records().first().map(CollectRecord::table),
            Some(SinkTable::CurrentHoldings)
        );
    }

    #[test]
    fn tables_have_fixed_titles_and_write_modes() {
        assert_eq!(
            SinkTable::ALL.map(|table| table.to_string()),
            [
                "현재 보유",
                "보유 스냅샷",
                "계좌 요약",
                "거래 내역",
                "공시",
                "뉴스",
                "일별 시세",
                "실행 기록",
            ]
        );
        for table in SinkTable::ALL {
            let expected = match table {
                SinkTable::CurrentHoldings => TableWriteMode::Overwrite,
                SinkTable::AccountSummaries => TableWriteMode::UpdateByKey,
                SinkTable::HoldingSnapshots
                | SinkTable::Transactions
                | SinkTable::Disclosures
                | SinkTable::News
                | SinkTable::DailyPrices
                | SinkTable::RunLog => TableWriteMode::AppendOnly,
            };
            assert_eq!(table.write_mode(), expected, "{table}");
        }
        assert_eq!(SinkTable::LOADED.len(), 7);
        assert!(!SinkTable::LOADED.contains(&SinkTable::RunLog));
        assert_eq!(SinkTarget::Data.to_string(), "data");
        assert_eq!(SinkTarget::Test.to_string(), "test");
        assert_eq!(RunOutcome::PartiallyFailed.to_string(), "일부 실패");
        assert!(
            SinkFailure::TablesMissing
                .to_string()
                .contains("notion-init")
        );
    }
}
