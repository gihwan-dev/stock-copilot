#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::future::Future;
    use std::path::{Path, PathBuf};
    use std::pin::Pin;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::SecretValue;
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use notion_sink::{NotionEndpoint, PaceClock};
    use stock_collect::cli::{CliArgument, CliError, Command, parse_args};
    use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
    use stock_collect::exit::CollectExit;
    use stock_collect::notion::{ClockUnavailable, CollectPlatform, NotionRuntime, WallClock};
    use stock_collect::secret_store::EnvSecretStore;
    use stock_collect::system_clock::TokioPace;
    use stock_collect::{run, run_with};
    use testkit::{FakeNotion, FakeNotionFault, FakeNotionRequest};

    const TOKEN: &str = "ntn_qzxjMARKERnotion0000000000000000000005tgby";
    const ACCOUNT_NUMBER: &str = "98765432101";
    const DATA_PAGE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaa0001";
    const TEST_PAGE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbb0002";
    const KINDS: [&str; 7] = [
        "현재 보유",
        "보유 스냅샷",
        "계좌 요약",
        "거래 내역",
        "공시",
        "뉴스",
        "일별 시세",
    ];

    const SAMPLE: &str = r#"{"kind":"current_holdings","as_of":"2026-12-15T15:40:00+09:00","account":"계좌 1","holdings":[{"name":"삼성전자","symbol":"005930","market":"KR","sector":"반도체","quantity":"10","average_price":"70000","current_price":"71000","market_value_krw":"710000","cost_krw":"700000","pnl_krw":"10000","return_rate":"1.43","weight":"100"}]}
{"kind":"holding_snapshot","date":"2026-12-15","account":"계좌 1","holding":{"name":"삼성전자","symbol":"005930","market":"KR","quantity":"10","average_price":"70000","current_price":"71000","market_value_krw":"710000"}}
{"kind":"account_summary","date":"2026-12-15","account":"계좌 1","total_market_value_krw":"710000","cash_krw":"290000","total_assets_krw":"1000000","unrealized_pnl_krw":"10000","realized_pnl_krw":"0","return_rate":"1.43","max_holding_weight":"100","top3_weight":"100","max_sector_weight":"100","hhi":"1","effective_holdings":"1","concentration":"쏠림"}
{"kind":"transaction","execution_id":"exec-0001","executed_at":"2026-12-15T09:01:02+09:00","account":"계좌 1","name":"삼성전자","symbol":"005930","market":"KR","side":"buy","quantity":"10","price":"70000","amount":"700000","fee_tax":"105","currency":"KRW"}
{"kind":"disclosure","source":"DART","id":"20261215000123","published_at":"2026-12-15T16:00:00+09:00","company":"삼성전자","symbol":"005930","title":"주요사항보고서","url":"https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261215000123"}
{"kind":"news","source":"연합뉴스","id":"yna-1","published_at":"2026-12-15T10:00:00Z","title":"반도체 수출 증가","url":"https://www.yna.co.kr/view/1","symbols":["005930"]}
{"kind":"daily_price","date":"2026-12-15","market":"US","symbol":"AAPL","name":"Apple","open":"250.1","high":"255","low":"249.5","close":"254.25","volume":"51234567","currency":"USD"}
"#;

    struct Env(Option<&'static str>);

    impl EnvSource for Env {
        fn read(&self, variable: CollectEnvVar) -> EnvReading {
            match (variable, self.0) {
                (CollectEnvVar::NotionToken, Some(token)) => {
                    EnvReading::Set(SecretValue::new(token.as_bytes().to_vec()))
                }
                (CollectEnvVar::NotionToken, None)
                | (
                    CollectEnvVar::TossClientId
                    | CollectEnvVar::TossClientSecret
                    | CollectEnvVar::DartApiKey
                    | CollectEnvVar::FredApiKey,
                    _,
                ) => EnvReading::Unset,
            }
        }
    }

    #[derive(Debug, Default)]
    struct VirtualPace {
        now: RwLock<Duration>,
    }

    impl PaceClock for VirtualPace {
        fn since_start(&self) -> Duration {
            *self.now.read().expect("now")
        }

        fn sleep(&self, span: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let mut now = self.now.write().expect("now");
            *now = now.saturating_add(span);
            Box::pin(std::future::ready(()))
        }
    }

    #[derive(Default)]
    struct TickingClock {
        reads: AtomicI64,
    }

    impl WallClock for TickingClock {
        fn read(&self) -> Result<Timestamp, ClockUnavailable> {
            let tick = self.reads.fetch_add(1, Ordering::SeqCst);
            Timestamp::from_parts(
                UnixSeconds::new(1_797_292_800_i64.saturating_add(tick)),
                Nanosecond::new(0),
                OffsetSeconds::new(32_400),
            )
            .map_err(|_error| ClockUnavailable)
        }
    }

    struct BrokenClock;

    impl WallClock for BrokenClock {
        fn read(&self) -> Result<Timestamp, ClockUnavailable> {
            Err(ClockUnavailable)
        }
    }

    struct Platform {
        port: u16,
        home: PathBuf,
        built: AtomicUsize,
        clock: Arc<dyn WallClock>,
    }

    impl CollectPlatform for Platform {
        fn notion_runtime(&self) -> Option<NotionRuntime> {
            self.built.fetch_add(1, Ordering::SeqCst);
            Some(NotionRuntime {
                home: Some(self.home.clone()),
                clock: Arc::clone(&self.clock),
                pace: Arc::new(VirtualPace::default()),
                endpoint: NotionEndpoint::local(self.port).expect("endpoint"),
            })
        }
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = testkit::canonical_temp_dir().expect("temp").join(format!(
                "stock-collect-{name}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir_all(&path).expect("scratch");
            Self(path)
        }

        fn write(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
            std::fs::write(&path, contents).expect("write");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            match std::fs::remove_dir_all(&self.0) {
                Ok(()) | Err(_) => {}
            }
        }
    }

    struct Setup {
        fake: FakeNotion,
        scratch: Scratch,
        platform: Platform,
    }

    fn config_text() -> String {
        format!(
            "# 노션 상위 페이지\n[notion]\ndata_page = \"{DATA_PAGE}\"\ntest_page = \"{TEST_PAGE}\"\n"
        )
    }

    fn setup(name: &str) -> Setup {
        let fake = FakeNotion::start(TOKEN, &[DATA_PAGE, TEST_PAGE]).expect("fake");
        let scratch = Scratch::new(name);
        scratch.write(".config/stock-collect/config.toml", &config_text());
        let platform = Platform {
            port: fake.port(),
            home: scratch.0.clone(),
            built: AtomicUsize::new(0),
            clock: Arc::new(TickingClock::default()),
        };
        Setup {
            fake,
            scratch,
            platform,
        }
    }

    struct Outcome {
        exit: CollectExit,
        stdout: String,
        stderr: String,
    }

    fn arguments(words: &[&str]) -> Vec<CliArgument> {
        words
            .iter()
            .map(|word| CliArgument::new(OsString::from(word)))
            .collect()
    }

    fn execute(setup: &Setup, words: &[&str], token: Option<&'static str>) -> Outcome {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let exit = run_with(
            &arguments(words),
            (&Env(token), &setup.platform),
            &mut stdout,
            &mut stderr,
        );
        Outcome {
            exit,
            stdout: String::from_utf8(stdout).expect("stdout"),
            stderr: String::from_utf8(stderr).expect("stderr"),
        }
    }

    fn path_text(path: &Path) -> &str {
        path.to_str().expect("utf-8 path")
    }

    fn assert_clean(outcome: &Outcome, requests: &[FakeNotionRequest]) {
        for secret in [TOKEN, ACCOUNT_NUMBER, "MARKER"] {
            assert!(!outcome.stdout.contains(secret), "{}", outcome.stdout);
            assert!(!outcome.stderr.contains(secret), "{}", outcome.stderr);
            for request in requests {
                assert!(!request.body.contains(secret), "{}", request.body);
                assert!(!request.path.contains(secret), "{}", request.path);
            }
        }
    }

    fn init(setup: &Setup) -> Outcome {
        execute(setup, &["notion-init", "--target", "test"], Some(TOKEN))
    }

    #[test]
    fn notion_commands_parse_their_options() {
        assert_eq!(
            parse_args(&arguments(&["notion-init", "--target", "data"])),
            Ok(Command::NotionInit(stock_collect::cli::NotionInitOptions {
                target: application::SinkTarget::Data,
                config: None,
            }))
        );
        assert_eq!(
            parse_args(&arguments(&[
                "notion-load",
                "--input=in.jsonl",
                "--target=test",
                "--config",
                "c.toml"
            ])),
            Ok(Command::NotionLoad(stock_collect::cli::NotionLoadOptions {
                target: application::SinkTarget::Test,
                config: Some(PathBuf::from("c.toml")),
                input: PathBuf::from("in.jsonl"),
            }))
        );
        let cases: [(&[&str], CliError); 7] = [
            (&["notion-init"], CliError::MissingTarget),
            (
                &["notion-init", "--target", "prod"],
                CliError::InvalidTarget,
            ),
            (&["notion-init", "--target"], CliError::MissingValue),
            (
                &["notion-init", "--target", "data", "--target", "test"],
                CliError::DuplicateOption,
            ),
            (
                &["notion-init", "--target", "data", "--input", "x"],
                CliError::UnknownOption,
            ),
            (&["notion-load", "--target", "data"], CliError::MissingInput),
            (
                &["notion-load", "--target", "data", "--input", "a", "extra"],
                CliError::MissingValue,
            ),
        ];
        for (words, expected) in cases {
            assert_eq!(parse_args(&arguments(words)), Err(expected), "{words:?}");
        }
        assert_eq!(
            parse_args(&arguments(&["notion-load", "--help"])),
            Ok(Command::Usage)
        );
    }

    #[test]
    fn notion_init_reports_only_counts_and_is_idempotent() {
        let setup = setup("init");
        let first = init(&setup);
        assert_eq!(first.exit, CollectExit::Success, "{}", first.stderr);
        assert_eq!(
            first.stdout.trim(),
            "노션 DB: 새로 만든 것 8개, 있던 것 0개"
        );
        let second = init(&setup);
        assert_eq!(second.exit, CollectExit::Success);
        assert_eq!(
            second.stdout.trim(),
            "노션 DB: 새로 만든 것 0개, 있던 것 8개"
        );
        assert_eq!(setup.fake.database_titles(TEST_PAGE).len(), 8);
        assert_eq!(setup.fake.database_titles(DATA_PAGE).len(), 0);
        assert_clean(&second, &setup.fake.requests());
    }

    #[test]
    fn missing_token_exits_with_its_own_code_before_any_request() {
        let setup = setup("token");
        for words in [
            &["notion-init", "--target", "data"][..],
            &["notion-load", "--target", "data", "--input", "x.jsonl"],
        ] {
            for token in [None, Some("   ")] {
                let outcome = execute(&setup, words, token);
                assert_eq!(outcome.exit, CollectExit::NotionTokenMissing, "{words:?}");
                assert_eq!(outcome.exit.status().as_u8(), 5);
                assert!(outcome.stderr.contains("STOCK_COLLECT_NOTION_TOKEN"));
                assert_eq!(outcome.stdout, "");
            }
        }
        assert_eq!(setup.fake.requests().len(), 0);
        assert_eq!(setup.platform.built.load(Ordering::SeqCst), 0);
        let codes: std::collections::BTreeSet<u8> = [
            CollectExit::Success,
            CollectExit::UsageError,
            CollectExit::RequiredEnvMissing,
            CollectExit::OutputFailed,
            CollectExit::NotionTokenMissing,
            CollectExit::ConfigInvalid,
            CollectExit::InputInvalid,
            CollectExit::NotionFailed,
            CollectExit::LoadPartiallyFailed,
            CollectExit::RuntimeUnavailable,
            CollectExit::ClockUnavailable,
        ]
        .into_iter()
        .map(|exit| exit.status().as_u8())
        .collect();
        assert_eq!(codes.len(), 11);
    }

    #[test]
    fn rejected_token_never_appears_in_output_or_requests() {
        let setup = setup("rejected");
        let outcome = execute(
            &setup,
            &["notion-init", "--target", "test"],
            Some("ntn_otherMARKERtoken000000000000000000000000"),
        );
        assert_eq!(outcome.exit, CollectExit::NotionFailed);
        assert!(!outcome.stderr.contains("ntn_other"), "{}", outcome.stderr);
        assert_clean(&outcome, &setup.fake.requests());
        let store = EnvSecretStore::notion_from_env(&Env(Some(TOKEN)));
        assert!(!format!("{store:?}").contains(TOKEN));
        assert_eq!(
            store
                .notion_token()
                .map(|value| value.as_exposed_secret().to_vec()),
            Some(TOKEN.as_bytes().to_vec())
        );
        assert!(
            EnvSecretStore::from_env(&Env(Some(TOKEN)))
                .notion_token()
                .is_none()
        );
    }

    #[test]
    fn config_problems_exit_with_config_code() {
        let setup = setup("config");
        let cases = [
            ("", "missing"),
            (
                "[notion]\ndata_page = \"zz\"\ntest_page = \"zz\"\n",
                "invalid",
            ),
            (
                "[notion]\ndata_page = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaa0001\"\n",
                "partial",
            ),
            ("[notion]\ntoken = \"x\"\n", "unknown"),
            (
                "[notion]\ndata_page = aaaaaaaaaaaaaaaaaaaaaaaaaaaa0001\n",
                "unquoted",
            ),
        ];
        for (contents, name) in cases {
            let path = setup.scratch.write(&format!("{name}.toml"), contents);
            let outcome = execute(
                &setup,
                &[
                    "notion-init",
                    "--target",
                    "data",
                    "--config",
                    path_text(&path),
                ],
                Some(TOKEN),
            );
            assert_eq!(outcome.exit, CollectExit::ConfigInvalid, "{name}");
        }
        let absent = execute(
            &setup,
            &[
                "notion-init",
                "--target",
                "data",
                "--config",
                "/nonexistent/stock.toml",
            ],
            Some(TOKEN),
        );
        assert_eq!(absent.exit, CollectExit::ConfigInvalid);
        assert_eq!(setup.fake.requests().len(), 0);
        let explicit = setup.scratch.write("other.toml", &config_text());
        let used = execute(
            &setup,
            &[
                "notion-init",
                "--target",
                "data",
                "--config",
                path_text(&explicit),
            ],
            Some(TOKEN),
        );
        assert_eq!(used.exit, CollectExit::Success, "{}", used.stderr);
        assert_eq!(setup.fake.database_titles(DATA_PAGE).len(), 8);
    }

    #[test]
    fn the_data_and_test_pages_must_differ() {
        let setup = setup("same-page");
        let hyphenated = String::from("BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBB0002");
        for (name, test_page) in [("same", TEST_PAGE), ("spelled", hyphenated.as_str())] {
            let contents =
                format!("[notion]\ndata_page = \"{TEST_PAGE}\"\ntest_page = \"{test_page}\"\n");
            let path = setup.scratch.write(&format!("{name}.toml"), &contents);
            for target in ["data", "test"] {
                let outcome = execute(
                    &setup,
                    &[
                        "notion-init",
                        "--target",
                        target,
                        "--config",
                        path_text(&path),
                    ],
                    Some(TOKEN),
                );
                assert_eq!(outcome.exit, CollectExit::ConfigInvalid, "{name} {target}");
                assert!(
                    outcome.stderr.contains("서로 다른 노션 페이지"),
                    "{}",
                    outcome.stderr
                );
            }
        }
        assert_eq!(setup.fake.requests().len(), 0);
    }

    #[test]
    fn offline_entry_point_refuses_notion_commands() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let exit = run(
            &arguments(&["notion-init", "--target", "data"]),
            &Env(Some(TOKEN)),
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(exit, CollectExit::RuntimeUnavailable);
    }

    fn load(setup: &Setup, input: &Path) -> Outcome {
        execute(
            setup,
            &[
                "notion-load",
                "--target",
                "test",
                "--input",
                path_text(input),
            ],
            Some(TOKEN),
        )
    }

    fn row_counts(setup: &Setup) -> Vec<usize> {
        KINDS
            .iter()
            .map(|title| setup.fake.active_rows(TEST_PAGE, title).len())
            .collect()
    }

    #[test]
    fn loading_the_same_jsonl_twice_keeps_every_table_row_count() {
        let setup = setup("load");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        let input = setup.scratch.write("in.jsonl", SAMPLE);
        let first = load(&setup, &input);
        assert_eq!(first.exit, CollectExit::Success, "{}", first.stderr);
        assert!(
            first
                .stdout
                .contains("뉴스: 추가 1, 갱신 0, 건너뜀 0, 실패 0, 보관 0"),
            "{}",
            first.stdout
        );
        assert_eq!(row_counts(&setup), [1, 1, 1, 1, 1, 1, 1]);
        let second = load(&setup, &input);
        assert_eq!(second.exit, CollectExit::Success, "{}", second.stderr);
        assert!(
            second
                .stdout
                .contains("현재 보유: 추가 0, 갱신 1, 건너뜀 0, 실패 0, 보관 0"),
            "{}",
            second.stdout
        );
        assert!(
            second
                .stdout
                .contains("합계: 추가 0, 갱신 1, 건너뜀 6, 실패 0, 보관 0"),
            "{}",
            second.stdout
        );
        assert_eq!(row_counts(&setup), [1, 1, 1, 1, 1, 1, 1]);
        let runs = setup.fake.active_rows(TEST_PAGE, "실행 기록");
        assert_eq!(runs.len(), 2);
        let last = runs.last().expect("run");
        assert_eq!(
            last.properties.pointer("/건너뜀/number"),
            Some(&serde_json::json!(6_u8))
        );
        assert_eq!(
            last.properties.pointer("/대상/select/name"),
            Some(&serde_json::json!("test"))
        );
        assert_eq!(
            last.properties.pointer("/결과/select/name"),
            Some(&serde_json::json!("성공"))
        );
        assert_eq!(setup.fake.active_rows(DATA_PAGE, "뉴스").len(), 0);
        assert_clean(&second, &setup.fake.requests());
    }

    #[test]
    fn account_numbers_in_input_are_rejected_and_never_sent() {
        let setup = setup("account");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        let before = setup.fake.requests().len();
        let extra_field = SAMPLE.replacen(
            "\"account\":\"계좌 1\",\"holdings\"",
            &format!("\"account\":\"계좌 1\",\"account_number\":\"{ACCOUNT_NUMBER}\",\"holdings\""),
            1,
        );
        let in_label = SAMPLE.replace("계좌 1", &format!("계좌 {ACCOUNT_NUMBER}"));
        let nested = SAMPLE.replacen(
            "\"sector\":\"반도체\"",
            &format!("\"sector\":\"반도체\",\"account_no\":\"{ACCOUNT_NUMBER}\""),
            1,
        );
        let renamed_key = SAMPLE.replacen("\"cash_krw\"", &format!("\"{ACCOUNT_NUMBER}\""), 1);
        for (name, contents) in [
            ("extra", extra_field),
            ("label", in_label),
            ("nested", nested),
            ("key", renamed_key),
        ] {
            let input = setup.scratch.write(&format!("{name}.jsonl"), &contents);
            let outcome = load(&setup, &input);
            assert_eq!(
                outcome.exit,
                CollectExit::InputInvalid,
                "{name}: {}",
                outcome.stderr
            );
            assert_eq!(outcome.stdout, "");
            assert_clean(&outcome, &setup.fake.requests());
        }
        assert_eq!(setup.fake.requests().len(), before);
        let input = setup.scratch.write("clean.jsonl", SAMPLE);
        let clean = load(&setup, &input);
        assert_eq!(clean.exit, CollectExit::Success);
        assert_clean(&clean, &setup.fake.requests());
    }

    #[test]
    fn separated_account_numbers_are_rejected_and_never_sent() {
        let setup = setup("separated");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        let before = setup.fake.requests().len();
        for label in ["9876-5432-1010", "9876 5432 1010", "98765-43210"] {
            let contents = SAMPLE.replace("계좌 1", label);
            let input = setup.scratch.write("separated.jsonl", &contents);
            let outcome = load(&setup, &input);
            assert_eq!(outcome.exit, CollectExit::InputInvalid, "{label}");
            assert!(outcome.stderr.contains("account"), "{}", outcome.stderr);
            assert!(!outcome.stderr.contains(label), "{}", outcome.stderr);
            let digits: String = label.chars().filter(char::is_ascii_digit).collect();
            for sent in setup.fake.requests() {
                assert!(!sent.body.contains(label), "{}", sent.body);
                assert!(!sent.body.contains(&digits), "{}", sent.body);
            }
        }
        assert_eq!(setup.fake.requests().len(), before);
    }

    #[test]
    fn account_numbers_in_broker_free_text_are_rejected_and_never_sent() {
        let setup = setup("broker-text");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        let before = setup.fake.requests().len();
        let cases = [
            (
                SAMPLE.replacen(
                    "\"name\":\"삼성전자\"",
                    "\"name\":\"계좌 9876-5432-1010\"",
                    1,
                ),
                "name",
                "9876-5432-1010",
            ),
            (
                SAMPLE.replace("\"sector\":\"반도체\"", "\"sector\":\"9876 5432 1010\""),
                "sector",
                "9876 5432 1010",
            ),
            (
                SAMPLE.replace(
                    "\"concentration\":\"쏠림\"",
                    "\"concentration\":\"9876.5432.10\"",
                ),
                "concentration",
                "9876.5432.10",
            ),
            (
                SAMPLE.replace("\"currency\":\"KRW\"", "\"currency\":\"KRW 9876/5432/10\""),
                "currency",
                "9876/5432/10",
            ),
        ];
        for (contents, field, secret) in cases {
            let input = setup.scratch.write("broker.jsonl", &contents);
            let outcome = load(&setup, &input);
            assert_eq!(outcome.exit, CollectExit::InputInvalid, "{field}");
            assert!(outcome.stderr.contains(field), "{}", outcome.stderr);
            assert!(!outcome.stderr.contains(secret), "{}", outcome.stderr);
        }
        assert_eq!(setup.fake.requests().len(), before);
        let ordinary = SAMPLE
            .replacen("\"name\":\"삼성전자\"", "\"name\":\"KODEX 200\"", 1)
            .replace(
                "\"name\":\"삼성전자\",\"symbol\":\"005930\",\"market\":\"KR\",\"side\"",
                "\"name\":\"TIGER 25-08 회사채\",\"symbol\":\"005930\",\"market\":\"KR\",\"side\"",
            );
        assert!(ordinary.contains("TIGER 25-08 회사채"));
        let input = setup.scratch.write("ordinary.jsonl", &ordinary);
        assert_eq!(load(&setup, &input).exit, CollectExit::Success);
        let names: Vec<String> = setup
            .fake
            .requests()
            .iter()
            .map(|sent| sent.body.clone())
            .collect();
        assert!(names.iter().any(|body| body.contains("KODEX 200")));
        assert!(names.iter().any(|body| body.contains("TIGER 25-08 회사채")));
    }

    #[test]
    fn account_numbers_split_by_unusual_marks_never_reach_notion() {
        let setup = setup("broker-marks");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        let cases = [
            (
                SAMPLE.replacen(
                    "\"name\":\"삼성전자\"",
                    "\"name\":\"계좌 9876\u{2010}543\u{2010}2101\"",
                    1,
                ),
                "name",
            ),
            (
                SAMPLE.replace("\"sector\":\"반도체\"", "\"sector\":\"9876_5432_101\""),
                "sector",
            ),
        ];
        for (contents, field) in cases {
            let input = setup.scratch.write("marks.jsonl", &contents);
            let outcome = load(&setup, &input);
            assert_eq!(outcome.exit, CollectExit::InputInvalid, "{field}");
            assert!(outcome.stderr.contains(field), "{}", outcome.stderr);
        }
        for sent in setup.fake.requests() {
            let digits: String = sent.body.chars().filter(char::is_ascii_digit).collect();
            assert!(!digits.contains("98765432101"), "{}", sent.body);
        }
    }

    #[test]
    fn key_separators_select_commas_and_lossy_numbers_are_rejected() {
        let setup = setup("reserved");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        let before = setup.fake.requests().len();
        let long_select = format!("\"sector\":\"{}\"", "가".repeat(101));
        let cases = [
            (SAMPLE.replace("계좌 1", "계좌,1"), "account"),
            (SAMPLE.replace("계좌 1", "계좌|1"), "account"),
            (
                SAMPLE.replace("\"sector\":\"반도체\"", "\"sector\":\"반도체,IT\""),
                "sector",
            ),
            (
                SAMPLE.replace("\"sector\":\"반도체\"", &long_select),
                "sector",
            ),
            (
                SAMPLE.replace("\"currency\":\"USD\"", "\"currency\":\"US,D\""),
                "currency",
            ),
            (
                SAMPLE.replace("\"source\":\"DART\"", "\"source\":\"DA|RT\""),
                "source",
            ),
            (
                SAMPLE.replace("\"source\":\"연합뉴스\"", "\"source\":\"연합,뉴스\""),
                "source",
            ),
            (SAMPLE.replace("\"id\":\"yna-1\"", "\"id\":\"yna|1\""), "id"),
            (
                SAMPLE.replace("\"execution_id\":\"exec-0001\"", "\"execution_id\":\"a|b\""),
                "execution_id",
            ),
            (
                SAMPLE.replace("\"symbol\":\"AAPL\"", "\"symbol\":\"AA|PL\""),
                "symbol",
            ),
            (
                SAMPLE.replace("\"close\":\"254.25\"", "\"close\":\"1234567890.123456\""),
                "close",
            ),
        ];
        for (contents, field) in cases {
            let input = setup.scratch.write("reserved.jsonl", &contents);
            let outcome = load(&setup, &input);
            assert_eq!(outcome.exit, CollectExit::InputInvalid, "{field}");
            assert!(
                outcome.stderr.contains(field),
                "{field}: {}",
                outcome.stderr
            );
        }
        assert_eq!(setup.fake.requests().len(), before);
    }

    #[test]
    fn fifteen_significant_digits_are_copied_exactly() {
        let setup = setup("exact");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        let exact = SAMPLE.replace("\"close\":\"254.25\"", "\"close\":\"123456789012.345\"");
        let input = setup.scratch.write("exact.jsonl", &exact);
        assert_eq!(load(&setup, &input).exit, CollectExit::Success);
        let prices = setup.fake.active_rows(TEST_PAGE, "일별 시세");
        assert_eq!(
            prices
                .first()
                .and_then(|row| row.properties.pointer("/종가/number")),
            Some(&serde_json::json!(123_456_789_012.345_f64))
        );
    }

    #[test]
    fn an_unreadable_clock_stops_before_any_write() {
        let mut setup = setup("clock");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        setup.platform.clock = Arc::new(BrokenClock);
        let before = setup.fake.requests().len();
        let input = setup.scratch.write("in.jsonl", SAMPLE);
        let outcome = load(&setup, &input);
        assert_eq!(outcome.exit, CollectExit::ClockUnavailable);
        assert_eq!(outcome.exit.status().as_u8(), 11);
        assert!(outcome.stderr.contains("시계"), "{}", outcome.stderr);
        assert_eq!(setup.fake.requests().len(), before);
    }

    #[test]
    fn the_process_pacer_measures_real_waits() {
        let pace = TokioPace::started();
        let first = pace.since_start();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(async { pace.sleep(Duration::from_millis(30)).await });
        let second = pace.since_start();
        assert!(
            second.saturating_sub(first) >= Duration::from_millis(30),
            "{first:?} {second:?}"
        );
    }

    #[test]
    fn malformed_records_are_rejected_with_line_numbers() {
        let setup = setup("malformed");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        let before = setup.fake.requests().len();
        let news = r#"{"kind":"news","source":"s","id":"1","published_at":"2026-12-15T10:00:00Z","title":"t","url":"https://e.x/1"}"#;
        let cases = [
            (news.replace("\"news\"", "\"podcast\""), "1번째"),
            (news.replace("https://e.x/1", "ftp://e.x/1"), "url"),
            (
                news.replace("2026-12-15T10:00:00Z", "2026-13-15T10:00:00Z"),
                "published_at",
            ),
            (
                format!("\n{}", news.replace("\"title\":\"t\",", "")),
                "2번째",
            ),
            (
                SAMPLE.replace(
                    "\"quantity\":\"10\",\"average_price\"",
                    "\"quantity\":10,\"average_price\"",
                ),
                "1번째",
            ),
            (
                SAMPLE.replace("\"close\":\"254.25\"", "\"close\":\"254,25\""),
                "close",
            ),
            (format!("{news}\n{{not json"), "2번째"),
            (
                format!(
                    "{}\n{}",
                    SAMPLE.lines().next().expect("first"),
                    SAMPLE.lines().next().expect("first")
                ),
                "current_holdings",
            ),
        ];
        for (contents, expected) in cases {
            let input = setup.scratch.write("bad.jsonl", &contents);
            let outcome = load(&setup, &input);
            assert_eq!(outcome.exit, CollectExit::InputInvalid, "{contents}");
            assert!(
                outcome.stderr.contains(expected),
                "{expected}: {}",
                outcome.stderr
            );
        }
        let missing = load(&setup, Path::new("/nonexistent/input.jsonl"));
        assert_eq!(missing.exit, CollectExit::InputInvalid);
        assert_eq!(setup.fake.requests().len(), before);
    }

    #[test]
    fn a_failed_run_is_completed_by_running_again() {
        let setup = setup("recover");
        assert_eq!(init(&setup).exit, CollectExit::Success);
        let lines = (1_u8..=6)
            .map(|index| {
                format!(
                    "{{\"kind\":\"news\",\"source\":\"s\",\"id\":\"{index}\",\"published_at\":\"2026-12-15T10:00:00Z\",\"title\":\"t{index}\",\"url\":\"https://e.x/{index}\"}}"
                )
            })
            .collect::<Vec<String>>()
            .join("\n");
        let input = setup.scratch.write("news.jsonl", &lines);
        let start = setup.fake.requests().len();
        let fifth_page = start + 4 + 1 + 1 + 5;
        for retry in 0..4 {
            setup
                .fake
                .inject(fifth_page + retry, FakeNotionFault::Status(500));
        }
        let first = load(&setup, &input);
        assert_eq!(
            first.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            first.stdout
        );
        assert_eq!(first.exit.status().as_u8(), 9);
        assert!(
            first
                .stdout
                .contains("뉴스: 추가 5, 갱신 0, 건너뜀 0, 실패 1"),
            "{}",
            first.stdout
        );
        assert_eq!(setup.fake.active_rows(TEST_PAGE, "뉴스").len(), 5);
        let second = load(&setup, &input);
        assert_eq!(second.exit, CollectExit::Success, "{}", second.stderr);
        assert!(
            second
                .stdout
                .contains("뉴스: 추가 1, 갱신 0, 건너뜀 5, 실패 0"),
            "{}",
            second.stdout
        );
        assert_eq!(setup.fake.active_rows(TEST_PAGE, "뉴스").len(), 6);
        let runs = setup.fake.active_rows(TEST_PAGE, "실행 기록");
        let results: Vec<Option<&serde_json::Value>> = runs
            .iter()
            .map(|row| row.properties.pointer("/결과/select/name"))
            .collect();
        assert_eq!(
            results,
            [
                Some(&serde_json::json!("일부 실패")),
                Some(&serde_json::json!("성공"))
            ]
        );
    }

    #[test]
    fn loading_before_init_fails_without_writing() {
        let setup = setup("uninit");
        let input = setup.scratch.write("in.jsonl", SAMPLE);
        let outcome = load(&setup, &input);
        assert_eq!(outcome.exit, CollectExit::NotionFailed);
        assert!(outcome.stderr.contains("notion-init"), "{}", outcome.stderr);
        assert!(
            setup
                .fake
                .requests()
                .iter()
                .all(|request| request.verb == "GET")
        );
    }

    #[test]
    fn usage_lists_the_notion_commands() {
        let setup = setup("usage");
        let outcome = execute(&setup, &["--help"], None);
        assert!(
            outcome
                .stdout
                .contains("stock-collect notion-init --target data|test")
        );
        assert!(
            outcome
                .stdout
                .contains("stock-collect notion-load --target data|test --input")
        );
        assert!(
            outcome
                .stdout
                .contains("~/.config/stock-collect/config.toml")
        );
    }
}
