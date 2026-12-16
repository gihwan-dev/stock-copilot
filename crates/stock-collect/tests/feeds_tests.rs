#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::fs::{File, OpenOptions};
    use std::future::Future;
    use std::path::{Path, PathBuf};
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
    use std::time::Duration;

    use application::SecretValue;
    use domain::{DataSource, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use serde_json::{Value, json};
    use sources::{SourceEndpoint, SourceWait};
    use stock_collect::cli::{CliArgument, CliError, Command, FeedsOptions, parse_args};
    use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
    use stock_collect::exit::CollectExit;
    use stock_collect::feeds::{FeedsRuntime, default_out_dir, source_name};
    use stock_collect::notion::{ClockUnavailable, CollectPlatform, NotionRuntime, WallClock};
    use stock_collect::records::parse_jsonl;
    use testkit::{FakeToss, FakeTossReply};

    const DART_KEY: &str = "dartQZXmarker4417key";
    const FRED_KEY: &str = "fredHGFmarker9921key";
    const BASE_SECONDS: i64 = 1_796_778_000;

    const KIND_PATH: &str = "/disclosure/rsstodaydistribute.do";
    const DART_RSS_PATH: &str = "/api/todayRSS.xml";
    const DART_API_PATH: &str = "/api/list.json";
    const FRED_PATH: &str = "/fred/series/observations";
    const TREASURY_PATH: &str = "/resource-center/data-chart-center/interest-rates/pages/xml";
    const PRESS_PATHS: [(&str, &str); 6] = [
        ("/feed/finance", "www.hankyung.com"),
        ("/rss/50200011/", "www.mk.co.kr"),
        ("/rss/market.xml", "www.yna.co.kr/market"),
        ("/rss/economy.xml", "www.yna.co.kr/economy"),
        ("/portal/bbs/B0000552/news.rss", "www.bok.or.kr"),
        ("/feeds/press_all.xml", "www.federalreserve.gov"),
    ];

    #[derive(Default)]
    struct VirtualTime(AtomicI64);

    impl VirtualTime {
        fn at(&self) -> Timestamp {
            let nanos = self.0.load(Ordering::SeqCst);
            Timestamp::from_parts(
                UnixSeconds::new(
                    BASE_SECONDS.saturating_add(nanos.checked_div(1_000_000_000).expect("div")),
                ),
                Nanosecond::new(u32::try_from(nanos.rem_euclid(1_000_000_000)).expect("nanos")),
                OffsetSeconds::new(0),
            )
            .expect("time")
        }

        fn waited_seconds(&self) -> i64 {
            self.0
                .load(Ordering::SeqCst)
                .checked_div(1_000_000_000)
                .expect("div")
        }

        fn advance(&self, seconds: i64) {
            self.0.fetch_add(
                seconds.checked_mul(1_000_000_000).expect("nanos"),
                Ordering::SeqCst,
            );
        }
    }

    impl WallClock for VirtualTime {
        fn read(&self) -> Result<Timestamp, ClockUnavailable> {
            Ok(self.at())
        }
    }

    impl SourceWait for VirtualTime {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(async move {
                self.0.fetch_add(
                    i64::try_from(duration.as_nanos()).expect("duration"),
                    Ordering::SeqCst,
                );
            })
        }
    }

    #[derive(Clone, Copy)]
    struct Env {
        dart: Option<&'static str>,
        fred: Option<&'static str>,
    }

    impl EnvSource for Env {
        fn read(&self, variable: CollectEnvVar) -> EnvReading {
            let value = match variable {
                CollectEnvVar::DartApiKey => self.dart,
                CollectEnvVar::FredApiKey => self.fred,
                CollectEnvVar::TossClientId
                | CollectEnvVar::TossClientSecret
                | CollectEnvVar::NotionToken => None,
            };
            value.map_or(EnvReading::Unset, |text| {
                EnvReading::Set(SecretValue::new(text.as_bytes().to_vec()))
            })
        }
    }

    const KEYED: Env = Env {
        dart: Some(DART_KEY),
        fred: Some(FRED_KEY),
    };
    const KEYLESS: Env = Env {
        dart: None,
        fred: None,
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = testkit::canonical_temp_dir().expect("temp").join(format!(
                "stock-collect-feeds-{name}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir_all(&path).expect("scratch");
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            match std::fs::remove_dir_all(&self.0) {
                Ok(()) | Err(_) => {}
            }
        }
    }

    struct Platform {
        port: u16,
        home: PathBuf,
        time: Arc<VirtualTime>,
    }

    impl CollectPlatform for Platform {
        fn notion_runtime(&self) -> Option<NotionRuntime> {
            None
        }

        fn feeds_runtime(&self) -> Option<FeedsRuntime> {
            let shared_clock = Arc::clone(&self.time);
            let shared_wait = Arc::clone(&self.time);
            let clock: Arc<dyn WallClock> = shared_clock;
            let wait: Arc<dyn SourceWait> = shared_wait;
            Some(FeedsRuntime {
                home: Some(self.home.clone()),
                clock,
                wait,
                endpoint: SourceEndpoint::local(self.port).expect("loopback"),
            })
        }
    }

    struct Setup {
        fake: FakeToss,
        scratch: Scratch,
        time: Arc<VirtualTime>,
    }

    struct Outcome {
        exit: CollectExit,
        stdout: String,
        stderr: String,
    }

    fn reply(body: &str) -> Vec<FakeTossReply> {
        vec![FakeTossReply {
            status: 200,
            body: body.to_owned(),
            retry_after: None,
        }]
    }

    fn failing(status: u16) -> Vec<FakeTossReply> {
        vec![FakeTossReply::status(status, &json!({"error": "down"}))]
    }

    fn kind_rss() -> String {
        let item = |title: &str, link: &str, date: &str, author: &str| {
            format!(
                "<item><title><![CDATA[{title}]]></title><link>{link}</link>{date}<author>{author}</author><category>공정공시</category></item>"
            )
        };
        let base = "https://kind.krx.co.kr/common/disclsviewer.do?method=search";
        [
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>KIND</title>".to_owned(),
            item("[유]삼성전자 영업(잠정)실적(공정공시)", &format!("{base}&amp;acptno=20261209000749"), "<pubDate>Wed, 09 Dec 2026 09:40:00 +0900</pubDate>", "삼성전자"),
            item("[코]알파코드 단일판매·공급계약체결", &format!("{base}&amp;acptno=20261209000812"), "<pubDate>Wed, 09 Dec 2026 09:45:00 +0900</pubDate>", "(주)알파코드"),
            item("[유]시각없음 기타경영사항", &format!("{base}&amp;acptno=20261209000900"), "", "시각없음"),
            item("[유]번호없음 기타경영사항", base, "<pubDate>Wed, 09 Dec 2026 09:50:00 +0900</pubDate>", "번호없음"),
            "</channel></rss>".to_owned(),
        ]
        .concat()
    }

    fn dart_rss() -> String {
        let item = |title: &str, receipt: &str| {
            format!(
                "<item><title>{title}</title><link>https://dart.fss.or.kr/dsaf001/main.do?rcpNo={receipt}</link><dc:date>2026-12-09T00:40:00Z</dc:date></item>"
            )
        };
        [
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><channel><title>DART</title>".to_owned(),
            item("(유가)삼성전자 - 영업(잠정)실적(공정공시)", "20261209800749"),
            item("구분 없는 제목", "20261209800750"),
            item("(코스닥)알파코드 - 보고서", "bad"),
            "</channel></rss>".to_owned(),
        ]
        .concat()
    }

    fn dart_row(receipt: &str, name: &str, stock: &str) -> Value {
        json!({"corp_cls": "Y", "corp_name": name, "corp_code": "00126380", "stock_code": stock,
               "report_nm": "영업(잠정)실적(공정공시)", "rcept_no": receipt, "flr_nm": name,
               "rcept_dt": "20261209", "rm": ""})
    }

    fn dart_page(page: u32, total: u32, rows: &[Value]) -> String {
        json!({"status": "000", "message": "정상", "page_no": page, "total_page": total,
               "total_count": rows.len(), "list": rows})
        .to_string()
    }

    fn press_rss(host: &str) -> String {
        let item = |number: u32, minute: u32| {
            format!(
                "<item><title>{host} 기사 {number}</title><link>https://{host}/article/{number}</link><pubDate>Wed, 09 Dec 2026 08:{minute:02}:00 +0900</pubDate></item>"
            )
        };
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>{host}</title>{}{}</channel></rss>",
            item(1, 10),
            item(2, 20)
        )
    }

    fn fred_json() -> String {
        json!({"observations": [
            {"date": "2026-12-01", "value": "6012.34"},
            {"date": "2026-12-02", "value": "."},
            {"date": "2026-12-03", "value": "6050.10"}
        ]})
        .to_string()
    }

    fn treasury_xml() -> String {
        let entry = |date: &str, short: &str, long: &str| {
            format!(
                "<entry><content type=\"application/xml\"><m:properties><d:NEW_DATE m:type=\"Edm.DateTime\">{date}T00:00:00</d:NEW_DATE><d:BC_1MONTH m:type=\"Edm.Double\">{short}</d:BC_1MONTH><d:BC_10YEAR m:type=\"Edm.Double\">{long}</d:BC_10YEAR></m:properties></content></entry>"
            )
        };
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><feed xmlns=\"http://www.w3.org/2005/Atom\" xmlns:d=\"http://schemas.microsoft.com/ado/2007/08/dataservices\" xmlns:m=\"http://schemas.microsoft.com/ado/2007/08/dataservices/metadata\"><title>T</title>{}{}</feed>",
            entry("2026-12-01", "4.05", "4.21"),
            entry("2026-12-02", "4.04", "4.18")
        )
    }

    impl Setup {
        fn new(name: &str) -> Self {
            let setup = Self {
                fake: FakeToss::start().expect("fake"),
                scratch: Scratch::new(name),
                time: Arc::new(VirtualTime::default()),
            };
            setup.route(KIND_PATH, None, reply(&kind_rss()));
            setup.route(DART_RSS_PATH, None, reply(&dart_rss()));
            let rows = [
                dart_row("20261209800749", "삼성전자", "005930"),
                dart_row("20261209000555", "알파코드", ""),
            ];
            setup.route(DART_API_PATH, None, reply(&dart_page(1, 1, &rows)));
            for (path, host) in PRESS_PATHS {
                setup.route(path, None, reply(&press_rss(host)));
            }
            setup.route(FRED_PATH, None, reply(&fred_json()));
            setup.route(TREASURY_PATH, None, reply(&treasury_xml()));
            setup
        }

        fn route(&self, path: &str, query: Option<&str>, replies: Vec<FakeTossReply>) {
            self.fake.route("GET", path, query, replies);
        }

        fn home(&self) -> PathBuf {
            self.scratch.0.join("home")
        }

        fn out_dir(&self) -> PathBuf {
            default_out_dir(&self.home())
        }

        fn platform(&self) -> Platform {
            Platform {
                port: self.fake.port(),
                home: self.home(),
                time: Arc::clone(&self.time),
            }
        }

        fn run_args(&self, words: &[&str], env: Env) -> Outcome {
            let arguments: Vec<CliArgument> = words
                .iter()
                .map(|word| CliArgument::new(OsString::from(word)))
                .collect();
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let exit = stock_collect::run_with(
                &arguments,
                (&env, &self.platform()),
                &mut stdout,
                &mut stderr,
            );
            Outcome {
                exit,
                stdout: String::from_utf8(stdout).expect("stdout"),
                stderr: String::from_utf8(stderr).expect("stderr"),
            }
        }

        fn run(&self, env: Env) -> Outcome {
            self.run_args(&["feeds"], env)
        }

        fn read(&self, file: &str) -> String {
            match std::fs::read_to_string(self.out_dir().join(file)) {
                Ok(text) => text,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(error) => panic!("{error}"),
            }
        }

        fn paths(&self) -> Vec<String> {
            self.fake
                .requests()
                .iter()
                .map(|request| request.path().to_owned())
                .collect()
        }
    }

    fn line<'text>(outcome: &'text Outcome, source: &str) -> &'text str {
        outcome
            .stdout
            .lines()
            .find(|text| text.starts_with(&format!("{source}: ")))
            .expect("source line")
    }

    const KEYED_LINES: [&str; 10] = [
        "KindDisclosure: 새 항목 2, 건너뜀 1, 시각 없음 1, 읽지 못한 항목 1, 실패 없음",
        "DartDisclosureApi: 새 항목 2, 건너뜀 0, 실패 없음",
        "DartDisclosureRss: 새 항목 0, 건너뜀 0, 실패 없음, 수집 안 함 DART API로 대신함",
        "Hankyung: 새 항목 2, 건너뜀 0, 실패 없음",
        "Maekyung: 새 항목 2, 건너뜀 0, 실패 없음",
        "Yonhap: 새 항목 4, 건너뜀 0, 실패 없음",
        "BankOfKorea: 새 항목 2, 건너뜀 0, 실패 없음",
        "FederalReserve: 새 항목 2, 건너뜀 0, 실패 없음",
        "Fred: 새 항목 16, 건너뜀 0, 실패 없음",
        "UsTreasury: 새 항목 4, 건너뜀 0, 실패 없음",
    ];

    #[test]
    fn feeds_writes_jsonl_that_notion_load_accepts() {
        let setup = Setup::new("first");
        let outcome = setup.run(KEYED);
        assert_eq!(outcome.stderr, "");
        assert_eq!(outcome.stdout, format!("{}\n", KEYED_LINES.join("\n")));
        assert_eq!(outcome.exit, CollectExit::Success);
        let disclosures = setup.read("disclosure.jsonl");
        let news = setup.read("news.jsonl");
        assert_eq!(
            parse_jsonl(&disclosures)
                .expect("disclosures")
                .as_records()
                .len(),
            4
        );
        assert_eq!(parse_jsonl(&news).expect("news").as_records().len(), 12);
        let first: Value =
            serde_json::from_str(disclosures.lines().next().expect("line")).expect("json");
        assert_eq!(
            first,
            json!({"kind": "disclosure", "source": "Kind", "id": "20261209000749",
                   "published_at": "2026-12-09T09:40:00+09:00", "company": "삼성전자", "symbol": null,
                   "title": "[유]삼성전자 영업(잠정)실적(공정공시)",
                   "url": first["url"].clone()})
        );
        assert!(disclosures.contains(
            "\"company\":\"삼성전자\",\"id\":\"20261209800749\",\"kind\":\"disclosure\",\"published_at\":\"2026-12-09T00:00:00+09:00\",\"source\":\"Dart\",\"symbol\":\"005930\""
        ));
        let macros = setup.read("macro.jsonl");
        assert_eq!(macros.lines().count(), 20);
        assert!(macros.contains(
            "{\"date\":\"2026-12-01\",\"kind\":\"macro_observation\",\"series\":\"SP500\",\"source\":\"Fred\",\"unit\":\"index_points\",\"value\":\"6012.34\"}"
        ));
        assert!(macros.contains("\"series\":\"UST_10Y\",\"source\":\"UsTreasury\",\"unit\":\"percent\",\"value\":\"4.18\""));
    }

    #[test]
    fn second_run_with_same_responses_adds_nothing() {
        let setup = Setup::new("again");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let before = setup.read("news.jsonl");
        let outcome = setup.run(KEYED);
        assert_eq!(outcome.exit, CollectExit::Success);
        for text in outcome.stdout.lines() {
            assert!(text.contains(": 새 항목 0,"), "{text}");
        }
        assert!(line(&outcome, "Fred").contains("건너뜀 16"));
        assert_eq!(setup.read("news.jsonl"), before);
    }

    #[test]
    fn lost_or_broken_state_recovers_without_duplicates() {
        let setup = Setup::new("state");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let disclosures = setup.read("disclosure.jsonl");
        std::fs::remove_file(setup.out_dir().join("state.json")).expect("remove");
        let lost = setup.run(KEYED);
        assert!(
            lost.stdout
                .lines()
                .all(|text| text.contains(": 새 항목 0,"))
        );
        assert!(!lost.stdout.contains("손상 복구"));
        std::fs::write(setup.out_dir().join("state.json"), "{").expect("break state");
        std::fs::write(setup.out_dir().join("source_status.json"), "[").expect("break status");
        let broken = setup.run(KEYED);
        assert!(
            broken
                .stdout
                .lines()
                .take(10)
                .all(|text| text.contains(": 새 항목 0,"))
        );
        assert!(
            broken.stdout.ends_with("수집 상태: 손상 복구 2\n"),
            "{}",
            broken.stdout
        );
        assert_eq!(setup.read("disclosure.jsonl"), disclosures);
        assert_eq!(broken.exit, CollectExit::Success);
    }

    #[test]
    fn damaged_output_lines_are_dropped_counted_and_not_duplicated() {
        let setup = Setup::new("lines");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let path = setup.out_dir().join("news.jsonl");
        let mut bytes = std::fs::read(&path).expect("news");
        bytes.extend_from_slice(b"{\"kind\":\"news\",\"source\n");
        bytes.extend_from_slice(&[0xff, 0xfe, b'\n']);
        std::fs::write(&path, &bytes).expect("damage");
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "Hankyung"),
            "Hankyung: 새 항목 0, 건너뜀 2, 손상 복구 2, 실패 없음"
        );
        assert_eq!(
            line(&outcome, "Maekyung"),
            "Maekyung: 새 항목 0, 건너뜀 2, 실패 없음"
        );
        assert_eq!(
            parse_jsonl(&setup.read("news.jsonl"))
                .expect("news")
                .as_records()
                .len(),
            12
        );
        assert_eq!(outcome.exit, CollectExit::Success);
    }

    #[test]
    fn missing_keys_skip_only_those_sources_and_dart_uses_rss() {
        let setup = Setup::new("keyless");
        let outcome = setup.run(KEYLESS);
        assert_eq!(
            line(&outcome, "DartDisclosureApi"),
            "DartDisclosureApi: 새 항목 0, 건너뜀 0, 실패 없음, 수집 안 함 키 없음(STOCK_COLLECT_DART_API_KEY)"
        );
        assert_eq!(
            line(&outcome, "DartDisclosureRss"),
            "DartDisclosureRss: 새 항목 1, 건너뜀 1, 회사명 없음 1, 읽지 못한 항목 1, 실패 없음"
        );
        assert_eq!(
            line(&outcome, "Fred"),
            "Fred: 새 항목 0, 건너뜀 0, 실패 없음, 수집 안 함 키 없음(STOCK_COLLECT_FRED_API_KEY)"
        );
        assert_eq!(outcome.exit, CollectExit::Success);
        let paths = setup.paths();
        assert!(
            !paths
                .iter()
                .any(|path| path == DART_API_PATH || path == FRED_PATH)
        );
        assert!(paths.iter().any(|path| path == DART_RSS_PATH));
        let disclosures = setup.read("disclosure.jsonl");
        assert_eq!(
            parse_jsonl(&disclosures).expect("valid").as_records().len(),
            3
        );
        assert!(disclosures.contains("\"company\":\"삼성전자\",\"id\":\"20261209800749\""));
        assert!(
            disclosures
                .contains("\"published_at\":\"2026-12-09T09:40:00+09:00\",\"source\":\"Dart\"")
        );
        let status = setup.read("source_status.json");
        assert!(status.contains("{\"source\":\"DartDisclosureRss\",\"state\":\"healthy\""));
        assert!(status.contains("{\"source\":\"DartDisclosureApi\",\"state\":\"not_configured\""));
    }

    fn every_written_file(dir: &Path) -> String {
        let mut text = String::new();
        for entry in std::fs::read_dir(dir).expect("dir") {
            let bytes = std::fs::read(entry.expect("entry").path()).expect("file");
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
        text
    }

    fn assert_no_keys(outcome: &Outcome, setup: &Setup) {
        let written = every_written_file(&setup.out_dir());
        for key in [DART_KEY, FRED_KEY] {
            assert!(!outcome.stdout.contains(key));
            assert!(!outcome.stderr.contains(key));
            assert!(!written.contains(key));
        }
        for marker in ["crtfc_key", "api_key", "opendart", "stlouisfed", "http"] {
            assert!(!outcome.stdout.contains(marker), "{marker}");
            assert!(!outcome.stderr.contains(marker), "{marker}");
        }
    }

    #[test]
    fn keys_reach_only_the_wire_and_never_outputs_or_files() {
        let setup = Setup::new("keys");
        let outcome = setup.run(KEYED);
        assert_no_keys(&outcome, &setup);
        let targets: Vec<String> = setup
            .fake
            .requests()
            .iter()
            .map(|request| request.target.clone())
            .collect();
        assert!(
            targets
                .iter()
                .any(|target| target.contains(&format!("crtfc_key={DART_KEY}")))
        );
        assert!(
            targets
                .iter()
                .any(|target| target.contains(&format!("api_key={FRED_KEY}")))
        );
        let failing_setup = Setup::new("keys-failing");
        failing_setup.route(DART_API_PATH, None, failing(500));
        failing_setup.route(FRED_PATH, None, failing(401));
        let failed = failing_setup.run(KEYED);
        assert_eq!(
            line(&failed, "DartDisclosureApi"),
            "DartDisclosureApi: 새 항목 0, 건너뜀 0, 실패 연결 실패"
        );
        assert_eq!(
            line(&failed, "Fred"),
            "Fred: 새 항목 0, 건너뜀 0, 실패 인증 거부"
        );
        assert_eq!(failed.exit, CollectExit::LoadPartiallyFailed);
        assert_no_keys(&failed, &failing_setup);
        let fred_calls = failing_setup
            .paths()
            .iter()
            .filter(|path| *path == FRED_PATH)
            .count();
        assert_eq!(fred_calls, 1);
    }

    #[test]
    fn malformed_keys_are_refused_before_sending() {
        let setup = Setup::new("bad-keys");
        let outcome = setup.run(Env {
            dart: Some("bad key+dartQZX"),
            fred: Some("bad/fredHGF"),
        });
        assert_eq!(
            line(&outcome, "DartDisclosureApi"),
            "DartDisclosureApi: 새 항목 0, 건너뜀 0, 실패 인증 거부"
        );
        assert_eq!(
            line(&outcome, "Fred"),
            "Fred: 새 항목 0, 건너뜀 0, 실패 인증 거부"
        );
        assert!(!outcome.stdout.contains("dartQZX") && !outcome.stdout.contains("fredHGF"));
        let paths = setup.paths();
        assert!(
            !paths
                .iter()
                .any(|path| path == DART_API_PATH || path == FRED_PATH)
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
    }

    #[test]
    fn one_failing_source_keeps_others_and_earlier_lines() {
        let setup = Setup::new("partial");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let disclosures = setup.read("disclosure.jsonl");
        setup.route(KIND_PATH, None, failing(503));
        setup.route("/feed/finance", None, reply("not a feed"));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 0, 건너뜀 0, 실패 연결 실패"
        );
        assert_eq!(
            line(&outcome, "Hankyung"),
            "Hankyung: 새 항목 0, 건너뜀 0, 실패 응답 형식"
        );
        assert_eq!(
            line(&outcome, "Maekyung"),
            "Maekyung: 새 항목 0, 건너뜀 2, 실패 없음"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(outcome.exit.status().as_u8(), 9);
        assert_eq!(setup.read("disclosure.jsonl"), disclosures);
        assert!(
            setup
                .read("source_status.json")
                .contains("{\"source\":\"KindDisclosure\",\"state\":\"unavailable\"")
        );
    }

    #[test]
    fn every_source_failing_is_a_dedicated_exit() {
        let setup = Setup::new("all-failed");
        for path in [KIND_PATH, DART_RSS_PATH, TREASURY_PATH] {
            setup.route(path, None, failing(500));
        }
        for (path, _host) in PRESS_PATHS {
            setup.route(path, None, failing(502));
        }
        let outcome = setup.run(KEYLESS);
        assert_eq!(
            outcome
                .stdout
                .lines()
                .filter(|text| text.contains("실패 연결 실패"))
                .count(),
            8
        );
        assert_eq!(outcome.exit, CollectExit::FeedsFailed);
        assert_eq!(outcome.exit.status().as_u8(), 14);
    }

    #[test]
    fn dart_later_page_failure_keeps_first_page_and_says_partial() {
        let setup = Setup::new("dart-pages");
        let first = [dart_row("20261209000001", "가나", "005930")];
        setup.route(
            DART_API_PATH,
            Some("page_no=1&"),
            reply(&dart_page(1, 3, &first)),
        );
        setup.route(DART_API_PATH, Some("page_no=2&"), failing(500));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "DartDisclosureApi"),
            "DartDisclosureApi: 새 항목 1, 건너뜀 0, 실패 연결 실패·일부만 받음"
        );
        assert!(setup.read("disclosure.jsonl").contains("20261209000001"));
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert!(
            setup
                .read("source_status.json")
                .contains("{\"source\":\"DartDisclosureApi\",\"state\":\"unavailable\"")
        );
    }

    #[test]
    fn dart_fetches_every_page_of_a_day() {
        let setup = Setup::new("dart-all-pages");
        for page in 1..=7_u32 {
            let rows = [dart_row(&format!("2026120900000{page}"), "가나", "")];
            let query = format!("page_no={page}&");
            setup.route(
                DART_API_PATH,
                Some(&query),
                reply(&dart_page(page, 7, &rows)),
            );
        }
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "DartDisclosureApi"),
            "DartDisclosureApi: 새 항목 7, 건너뜀 0, 실패 없음"
        );
        assert_eq!(dart_targets(&setup).len(), 7);
        assert_eq!(outcome.exit, CollectExit::Success);
    }

    #[test]
    fn requests_follow_the_shared_pacing_and_known_paths() {
        let setup = Setup::new("pacing");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let paths: BTreeSet<String> = setup.paths().into_iter().collect();
        let mut expected: BTreeSet<String> = [KIND_PATH, DART_API_PATH, FRED_PATH, TREASURY_PATH]
            .iter()
            .map(|path| (*path).to_owned())
            .collect();
        expected.extend(PRESS_PATHS.iter().map(|(path, _host)| (*path).to_owned()));
        assert_eq!(paths, expected);
        assert_eq!(setup.paths().len(), 17);
        assert!(
            setup.time.waited_seconds() >= 35,
            "{}",
            setup.time.waited_seconds()
        );
    }

    #[test]
    fn output_folder_inside_a_repository_or_with_parent_steps_is_refused() {
        let setup = Setup::new("placement");
        let repo = setup.scratch.0.join("repo");
        std::fs::create_dir_all(repo.join(".git")).expect("git");
        let inside = repo.join("data").join("feeds");
        let refused = setup.run_args(
            &["feeds", "--out-dir", inside.to_str().expect("path")],
            KEYED,
        );
        assert_eq!(refused.exit, CollectExit::ConfigInvalid);
        assert!(refused.stderr.contains("git 작업 사본"));
        assert!(!inside.exists());
        let stepped = setup.scratch.0.join("a").join("..").join("b");
        let parent = setup.run_args(
            &["feeds", "--out-dir", stepped.to_str().expect("path")],
            KEYED,
        );
        assert_eq!(parent.exit, CollectExit::ConfigInvalid);
        assert!(parent.stderr.contains("`..`"));
        assert_eq!(setup.fake.requests().len(), 0);
    }

    #[test]
    fn a_running_collection_blocks_another_in_the_same_folder() {
        let setup = Setup::new("locked");
        std::fs::create_dir_all(setup.out_dir()).expect("out");
        let holder: File = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(setup.out_dir().join(".feeds.lock"))
            .expect("lock file");
        holder.try_lock().expect("hold");
        let outcome = setup.run(KEYED);
        assert_eq!(outcome.exit, CollectExit::OutputFailed);
        assert!(outcome.stderr.contains("다른 feeds 수집"));
        assert_eq!(setup.fake.requests().len(), 0);
    }

    #[test]
    fn feeds_arguments_parse_like_toss() {
        let parse = |words: &[&str]| {
            parse_args(
                &words
                    .iter()
                    .map(|word| CliArgument::new(OsString::from(word)))
                    .collect::<Vec<CliArgument>>(),
            )
        };
        assert_eq!(
            parse(&["feeds"]),
            Ok(Command::Feeds(FeedsOptions { out_dir: None }))
        );
        let chosen = Ok(Command::Feeds(FeedsOptions {
            out_dir: Some(PathBuf::from("/tmp/x")),
        }));
        assert_eq!(parse(&["feeds", "--out-dir", "/tmp/x"]), chosen);
        assert_eq!(parse(&["feeds", "--out-dir=/tmp/x"]), chosen);
        assert_eq!(parse(&["feeds", "--help"]), Ok(Command::Usage));
        assert_eq!(parse(&["feeds", "--out-dir"]), Err(CliError::MissingValue));
        assert_eq!(
            parse(&["feeds", "--app-stopped"]),
            Err(CliError::UnknownOption)
        );
        assert_eq!(
            parse(&["feeds", "extra"]),
            Err(CliError::UnexpectedArgument)
        );
        assert_eq!(
            parse(&["feeds", "--out-dir", "/a", "--out-dir", "/b"]),
            Err(CliError::DuplicateOption)
        );
    }

    #[test]
    fn printed_source_names_match_the_app_diagnostics_identifiers() {
        for source in DataSource::all() {
            assert_eq!(source_name(source), format!("{source:?}"));
        }
    }

    fn deferred(status: u16, seconds: u32) -> Vec<FakeTossReply> {
        vec![FakeTossReply {
            status,
            body: json!({"error": "busy"}).to_string(),
            retry_after: Some(seconds),
        }]
    }

    fn dart_status(code: &str) -> Vec<FakeTossReply> {
        reply(&json!({"status": code, "message": "안내"}).to_string())
    }

    fn dart_targets(setup: &Setup) -> Vec<String> {
        setup
            .fake
            .requests()
            .iter()
            .filter(|request| request.path() == DART_API_PATH)
            .map(|request| request.target.clone())
            .collect()
    }

    fn asked_day(targets: &[String], day: &str) -> usize {
        targets
            .iter()
            .filter(|target| target.contains(&format!("bgn_de={day}&end_de={day}&")))
            .count()
    }

    const FALLBACK_LINE: &str = "DartDisclosureRss: 새 항목 1, 건너뜀 1, 회사명 없음 1, 읽지 못한 항목 1, 실패 없음, DART API 실패로 대신 수집";

    #[test]
    fn a_long_retry_after_ends_only_that_source_within_its_budget() {
        let setup = Setup::new("budget");
        setup.route(FRED_PATH, Some("series_id=SP500&"), deferred(503, 7200));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "Fred"),
            "Fred: 새 항목 0, 건너뜀 0, 실패 연결 실패·요청 한도"
        );
        assert_eq!(
            line(&outcome, "UsTreasury"),
            "UsTreasury: 새 항목 4, 건너뜀 0, 실패 없음"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        let first = setup.time.waited_seconds();
        assert!(first <= 645, "{first}");
        let fred_calls = setup
            .paths()
            .iter()
            .filter(|path| *path == FRED_PATH)
            .count();
        assert_eq!(fred_calls, 1);
        assert!(
            setup
                .read("source_status.json")
                .contains("{\"source\":\"Fred\",\"state\":\"unavailable\"")
        );
        let again = setup.run(KEYED);
        assert_eq!(again.exit, CollectExit::LoadPartiallyFailed);
        let second = setup.time.waited_seconds().saturating_sub(first);
        assert!(second <= 645, "{second}");
    }

    #[test]
    fn a_long_retry_after_on_one_yonhap_address_does_not_hold_the_run() {
        let setup = Setup::new("yonhap-budget");
        setup.route("/rss/market.xml", None, vec![FakeTossReply::limited(7200)]);
        let outcome = setup.run(KEYED);
        let yonhap = line(&outcome, "Yonhap");
        assert!(!yonhap.contains("실패 없음"), "{yonhap}");
        assert_eq!(
            line(&outcome, "BankOfKorea"),
            "BankOfKorea: 새 항목 2, 건너뜀 0, 실패 없음"
        );
        let waited = setup.time.waited_seconds();
        assert!(waited <= 645, "{waited}");
    }

    #[test]
    fn a_long_retry_after_between_dart_days_is_cut_and_rss_takes_over() {
        let setup = Setup::new("dart-budget");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        setup.time.advance(2 * 86_400);
        setup.route(DART_API_PATH, Some("bgn_de=20261211&"), deferred(503, 7200));
        let before = setup.time.waited_seconds();
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "DartDisclosureApi"),
            "DartDisclosureApi: 새 항목 0, 건너뜀 0, 실패 연결 실패·요청 한도"
        );
        assert_eq!(
            line(&outcome, "DartDisclosureRss"),
            format!(
                "{}, 이전 날 공백 가능",
                FALLBACK_LINE.replace("새 항목 1, 건너뜀 1", "새 항목 0, 건너뜀 2")
            )
        );
        let waited = setup.time.waited_seconds().saturating_sub(before);
        assert!(waited <= 720, "{waited}");
        assert_eq!(
            line(&outcome, "Fred"),
            "Fred: 새 항목 0, 건너뜀 16, 실패 없음"
        );
    }

    #[test]
    fn any_dart_api_failure_collects_the_rss_in_the_same_run() {
        for (name, replies) in [
            ("401", failing(401)),
            ("503", failing(503)),
            ("020", dart_status("020")),
            ("010", dart_status("010")),
        ] {
            let setup = Setup::new(&format!("fallback-{name}"));
            setup.route(DART_API_PATH, None, replies);
            let outcome = setup.run(KEYED);
            assert!(
                !line(&outcome, "DartDisclosureApi").contains("실패 없음"),
                "{name}"
            );
            assert_eq!(line(&outcome, "DartDisclosureRss"), FALLBACK_LINE, "{name}");
            assert!(
                setup.paths().iter().any(|path| path == DART_RSS_PATH),
                "{name}"
            );
            assert!(
                setup
                    .read("disclosure.jsonl")
                    .contains("\"id\":\"20261209800749\""),
                "{name}"
            );
            assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed, "{name}");
        }
    }

    #[test]
    fn dart_api_catches_up_from_the_last_success_and_today_only_feeds_say_so() {
        let setup = Setup::new("gap");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let first = dart_targets(&setup);
        assert_eq!(first.len(), 1);
        assert_eq!(asked_day(&first, "20261209"), 1);
        setup.time.advance(2 * 86_400);
        let later = setup.run(KEYED);
        let targets = dart_targets(&setup);
        for day in ["20261209", "20261210", "20261211"] {
            assert_eq!(asked_day(&targets[1..], day), 1, "{day}");
        }
        assert_eq!(targets.len(), 4);
        assert!(
            line(&later, "KindDisclosure").ends_with(", 이전 날 공백 가능"),
            "{}",
            later.stdout
        );
        assert!(!line(&later, "DartDisclosureApi").contains("공백"));
        assert_eq!(later.exit, CollectExit::Success);
        let same_day = setup.run(KEYED);
        assert!(!same_day.stdout.contains("공백"), "{}", same_day.stdout);
        let after = dart_targets(&setup);
        assert_eq!(after.len(), 5);
        assert_eq!(asked_day(&after[4..], "20261211"), 1);
    }

    #[test]
    fn dart_catch_up_is_capped_at_seven_days_and_says_so() {
        let setup = Setup::new("long-gap");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        setup.time.advance(10 * 86_400);
        let outcome = setup.run(KEYED);
        let targets = dart_targets(&setup);
        assert_eq!(targets.len(), 8);
        for day in 13_u32..=19 {
            assert_eq!(
                asked_day(&targets[1..], &format!("202612{day}")),
                1,
                "{day}"
            );
        }
        assert_eq!(asked_day(&targets[1..], "20261212"), 0);
        assert!(
            line(&outcome, "DartDisclosureApi").ends_with(", 이전 날 공백 가능"),
            "{}",
            outcome.stdout
        );
        assert!(line(&outcome, "KindDisclosure").ends_with(", 이전 날 공백 가능"));
    }

    #[test]
    fn dart_rss_after_a_past_day_says_earlier_gap() {
        let setup = Setup::new("rss-gap");
        assert_eq!(setup.run(KEYLESS).exit, CollectExit::Success);
        setup.time.advance(86_400);
        let outcome = setup.run(KEYLESS);
        assert!(
            line(&outcome, "DartDisclosureRss").ends_with(", 이전 날 공백 가능"),
            "{}",
            outcome.stdout
        );
    }

    #[test]
    fn dart_no_data_on_a_later_page_with_pages_left_is_partial() {
        let setup = Setup::new("dart-013");
        let first = [dart_row("20261209000001", "가나", "005930")];
        setup.route(
            DART_API_PATH,
            Some("page_no=1&"),
            reply(&dart_page(1, 3, &first)),
        );
        setup.route(DART_API_PATH, Some("page_no=2&"), dart_status("013"));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "DartDisclosureApi"),
            "DartDisclosureApi: 새 항목 1, 건너뜀 0, 실패 일부만 받음"
        );
        assert!(
            !setup
                .read("source_status.json")
                .contains("{\"source\":\"DartDisclosureApi\",\"state\":\"healthy\"")
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
    }

    fn hankyung_rss(items: &[(&str, &str)]) -> String {
        let body = items
            .iter()
            .map(|(title, link)| {
                [
                    "<item><title>",
                    title,
                    "</title><link>",
                    link,
                    "</link><pubDate>Wed, 09 Dec 2026 08:10:00 +0900</pubDate></item>",
                ]
                .concat()
            })
            .collect::<Vec<String>>()
            .concat();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>H</title>{body}</channel></rss>"
        )
    }

    #[test]
    fn overlong_titles_are_cut_at_the_notion_limit_and_long_addresses_skipped() {
        let setup = Setup::new("long-title");
        let title = "가".repeat(2100);
        let address = format!("https://www.hankyung.com/article/{}", "a".repeat(2100));
        let body = hankyung_rss(&[
            (&title, "https://www.hankyung.com/article/1"),
            ("보통 기사", "https://www.hankyung.com/article/2"),
            ("긴 주소 기사", &address),
        ]);
        setup.route("/feed/finance", None, reply(&body));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "Hankyung"),
            "Hankyung: 새 항목 2, 건너뜀 1, 잘림 1, 주소 김 1, 실패 없음"
        );
        assert_eq!(outcome.exit, CollectExit::Success);
        let news = setup.read("news.jsonl");
        let stored = parse_jsonl(&news).expect("news accepted");
        assert_eq!(stored.as_records().len(), 12);
        let cut = news
            .lines()
            .map(|text| serde_json::from_str::<Value>(text).expect("json"))
            .find(|value| value["url"] == "https://www.hankyung.com/article/1")
            .expect("cut title");
        assert_eq!(cut["title"].as_str().expect("title").chars().count(), 2000);
        let again = setup.run(KEYED);
        assert_eq!(
            line(&again, "Hankyung"),
            "Hankyung: 새 항목 0, 건너뜀 3, 잘림 1, 주소 김 1, 실패 없음"
        );
        assert_eq!(again.exit, CollectExit::Success);
    }

    #[test]
    fn an_unwritable_output_file_is_a_storage_failure() {
        let setup = Setup::new("storage");
        std::fs::create_dir_all(setup.out_dir().join("news.jsonl")).expect("blocker");
        let outcome = setup.run(KEYED);
        for name in [
            "Hankyung",
            "Maekyung",
            "Yonhap",
            "BankOfKorea",
            "FederalReserve",
        ] {
            assert!(
                line(&outcome, name).ends_with("실패 저장 실패"),
                "{}",
                outcome.stdout
            );
        }
        assert_eq!(
            line(&outcome, "Fred"),
            "Fred: 새 항목 16, 건너뜀 0, 실패 없음"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
    }

    #[test]
    fn dart_rss_items_without_title_or_link_are_unreadable_like_the_app() {
        let setup = Setup::new("rss-empty");
        let rss = dart_rss().replace(
            "</channel>",
            "<item><title></title><link>https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261209800751</link></item><item><title>(유가)가나 - 보고서</title><link></link></item></channel>",
        );
        setup.route(DART_RSS_PATH, None, reply(&rss));
        let outcome = setup.run(KEYLESS);
        assert_eq!(
            line(&outcome, "DartDisclosureRss"),
            "DartDisclosureRss: 새 항목 1, 건너뜀 1, 회사명 없음 1, 읽지 못한 항목 3, 실패 없음"
        );
    }

    fn kind_items(count: usize) -> String {
        let base = "https://kind.krx.co.kr/common/disclsviewer.do?method=search";
        let items = (0..count)
            .map(|index| {
                [
                    "<item><title><![CDATA[[유]가나 기타경영사항]]></title><link>",
                    base,
                    "&amp;acptno=2026120901",
                    &format!("{index:04}"),
                    "</link><pubDate>Wed, 09 Dec 2026 09:40:00 +0900</pubDate><author>가나</author><category>공정공시</category></item>",
                ]
                .concat()
            })
            .collect::<Vec<String>>()
            .concat();
        [
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>KIND</title>",
            &items,
            "</channel></rss>",
        ]
        .concat()
    }

    fn third_run_targets(setup: &Setup, before: usize) -> Vec<String> {
        dart_targets(setup).into_iter().skip(before).collect()
    }

    #[test]
    fn rss_fallback_success_does_not_move_the_api_catch_up_start() {
        let setup = Setup::new("anchor-rss");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        setup.time.advance(2 * 86_400);
        setup.route(DART_API_PATH, Some("bgn_de=20261211&"), deferred(503, 7200));
        let cut = setup.run(KEYED);
        assert!(line(&cut, "DartDisclosureRss").contains("DART API 실패로 대신 수집"));
        setup.route(
            DART_API_PATH,
            Some("bgn_de=20261211&"),
            reply(&dart_page(1, 1, &[])),
        );
        let before = dart_targets(&setup).len();
        setup.time.advance(86_400);
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let third = third_run_targets(&setup, before);
        for day in ["20261209", "20261210", "20261211", "20261212"] {
            assert_eq!(asked_day(&third, day), 1, "{day} {third:?}");
        }
    }

    #[test]
    fn rss_no_data_after_api_failure_does_not_move_the_api_catch_up_start() {
        let setup = Setup::new("anchor-rss-empty");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        setup.time.advance(2 * 86_400);
        setup.route(DART_API_PATH, None, failing(500));
        setup.route(
            DART_RSS_PATH,
            None,
            reply("<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>DART</title></channel></rss>"),
        );
        assert_eq!(setup.run(KEYED).exit, CollectExit::LoadPartiallyFailed);
        let rows = [dart_row("20261209800749", "삼성전자", "005930")];
        setup.route(DART_API_PATH, None, reply(&dart_page(1, 1, &rows)));
        let before = dart_targets(&setup).len();
        setup.time.advance(86_400);
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let third = third_run_targets(&setup, before);
        assert_eq!(asked_day(&third, "20261209"), 1, "{third:?}");
        assert_eq!(third.len(), 4);
    }

    #[test]
    fn storage_failure_keeps_the_catch_up_start_and_shows_what_was_received() {
        let setup = Setup::new("anchor-storage");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        setup.time.advance(3 * 86_400);
        let file = setup.out_dir().join("disclosure.jsonl");
        std::fs::remove_file(&file).expect("remove");
        std::fs::create_dir_all(&file).expect("blocker");
        let blocked = setup.run(KEYED);
        assert_eq!(blocked.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(
            line(&blocked, "DartDisclosureApi"),
            "DartDisclosureApi: 받음 8, 건너뜀 0, 실패 저장 실패"
        );
        assert!(
            line(&blocked, "KindDisclosure").starts_with("KindDisclosure: 받음 2, 건너뜀 1,"),
            "{}",
            blocked.stdout
        );
        assert!(!setup.read("source_status.json").contains(
            "{\"source\":\"DartDisclosureApi\",\"state\":\"healthy\",\"last_success_at\":1797"
        ));
        std::fs::remove_dir(&file).expect("unblock");
        let before = dart_targets(&setup).len();
        setup.time.advance(86_400);
        let next = setup.run(KEYED);
        let third = third_run_targets(&setup, before);
        for day in ["20261209", "20261210", "20261211", "20261212", "20261213"] {
            assert_eq!(asked_day(&third, day), 1, "{day} {third:?}");
        }
        assert!(line(&next, "KindDisclosure").ends_with(", 이전 날 공백 가능"));
    }

    #[test]
    fn dart_pages_cut_by_the_budget_are_partial_fall_back_and_are_retried() {
        let setup = Setup::new("dart-many-pages");
        let rows = [dart_row("20261209000001", "가나", "005930")];
        setup.route(DART_API_PATH, None, reply(&dart_page(1, 100, &rows)));
        let outcome = setup.run(KEYED);
        let api = line(&outcome, "DartDisclosureApi");
        assert!(
            api.contains("요청 한도") && api.contains("일부만 받음"),
            "{api}"
        );
        assert!(line(&outcome, "DartDisclosureRss").contains("DART API 실패로 대신 수집"));
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert!(dart_targets(&setup).len() > 5);
        setup.route(DART_API_PATH, None, reply(&dart_page(1, 1, &rows)));
        let before = dart_targets(&setup).len();
        setup.time.advance(86_400);
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let next = third_run_targets(&setup, before);
        assert_eq!(asked_day(&next, "20261209"), 1, "{next:?}");
    }

    #[test]
    fn kind_reaching_its_page_size_is_a_visible_partial_failure() {
        let setup = Setup::new("kind-cap");
        setup.route(KIND_PATH, None, reply(&kind_items(500)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 500, 건너뜀 0, 실패 상한 도달 가능 누락"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        let below = Setup::new("kind-below-cap");
        below.route(KIND_PATH, None, reply(&kind_items(499)));
        assert_eq!(below.run(KEYED).exit, CollectExit::Success);
    }

    fn kind_numbered(numbers: &[usize]) -> String {
        let base = "https://kind.krx.co.kr/common/disclsviewer.do?method=search";
        let items = numbers
            .iter()
            .map(|index| {
                let minutes = index
                    .checked_div(3)
                    .and_then(|step| step.checked_add(240))
                    .expect("minutes");
                [
                    "<item><title><![CDATA[[유]가나 기타경영사항]]></title><link>",
                    base,
                    "&amp;acptno=2026120901",
                    &format!("{index:04}"),
                    &format!(
                        "</link><pubDate>Wed, 09 Dec 2026 {:02}:{:02}:00 +0900</pubDate>",
                        minutes.checked_div(60).expect("hour"),
                        minutes.checked_rem(60).expect("minute")
                    ),
                    "<author>가나</author><category>공정공시</category></item>",
                ]
                .concat()
            })
            .collect::<Vec<String>>()
            .concat();
        [
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>KIND</title>",
            &items,
            "</channel></rss>",
        ]
        .concat()
    }

    fn newest_first(numbers: std::ops::Range<usize>) -> Vec<usize> {
        numbers.rev().collect()
    }

    fn kind_status(setup: &Setup) -> Value {
        let document: Value =
            serde_json::from_str(&setup.read("source_status.json")).expect("status");
        document["sources"]
            .as_array()
            .expect("sources")
            .iter()
            .find(|entry| entry["source"] == "KindDisclosure")
            .cloned()
            .expect("kind status")
    }

    #[test]
    fn kind_at_its_page_size_overlapping_an_earlier_run_is_not_a_cap_failure() {
        let setup = Setup::new("kind-cap-overlap");
        setup.route(KIND_PATH, None, reply(&kind_items(500)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(kind_status(&setup)["state"], "unavailable");
        let later = newest_first(444..944);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        setup.time.advance(600);
        let started = BASE_SECONDS + setup.time.waited_seconds();
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 444, 건너뜀 56, 실패 없음",
            "{}",
            outcome.stdout
        );
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        let status = kind_status(&setup);
        assert_eq!(status["state"], "healthy");
        assert_eq!(status["last_success_at"], json!(started));
    }

    #[test]
    fn kind_at_its_page_size_overlapping_only_in_its_oldest_minute_is_a_cap_failure() {
        let setup = Setup::new("kind-cap-tail-minute");
        let first = newest_first(0..10);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&first)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let later = newest_first(9..509);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 499, 건너뜀 1, 실패 상한 도달 가능 누락"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(kind_status(&setup)["state"], "unavailable");
    }

    #[test]
    fn kind_at_its_page_size_overlapping_one_item_after_its_oldest_minute_is_not_a_cap_failure() {
        let setup = Setup::new("kind-cap-one-later");
        setup.route(KIND_PATH, None, reply(&kind_numbered(&[12])));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let later = newest_first(9..509);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 499, 건너뜀 1, 실패 없음"
        );
        assert_eq!(outcome.exit, CollectExit::Success);
        assert_eq!(kind_status(&setup)["state"], "healthy");
    }

    #[test]
    fn kind_at_its_page_size_without_overlap_with_an_earlier_run_is_a_cap_failure() {
        let setup = Setup::new("kind-cap-apart");
        setup.route(KIND_PATH, None, reply(&kind_items(499)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        assert_eq!(kind_status(&setup)["state"], "healthy");
        let later = newest_first(499..999);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        setup.time.advance(600);
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 500, 건너뜀 0, 실패 상한 도달 가능 누락"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        let status = kind_status(&setup);
        assert_eq!(status["state"], "unavailable");
        assert_eq!(status["last_success_at"], json!(BASE_SECONDS));
    }

    #[test]
    fn kind_at_its_page_size_on_the_first_run_is_a_cap_failure() {
        let setup = Setup::new("kind-cap-first");
        setup.route(KIND_PATH, None, reply(&kind_items(500)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 500, 건너뜀 0, 실패 상한 도달 가능 누락"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        let status = kind_status(&setup);
        assert_eq!(status["state"], "unavailable");
        assert_eq!(status["last_success_at"], Value::Null);
    }

    #[test]
    fn kind_repeating_its_own_items_in_one_capped_response_is_still_a_cap_failure() {
        let setup = Setup::new("kind-cap-self");
        let doubled: Vec<usize> = (0..250).rev().flat_map(|index| [index, index]).collect();
        setup.route(KIND_PATH, None, reply(&kind_numbered(&doubled)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 250, 건너뜀 250, 실패 상한 도달 가능 누락"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
    }

    #[test]
    fn kind_overlap_check_reports_damage_it_repairs_on_the_kind_line() {
        let setup = Setup::new("kind-cap-damaged");
        setup.route(KIND_PATH, None, reply(&kind_items(10)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        std::io::Write::write_all(
            &mut OpenOptions::new()
                .append(true)
                .open(setup.out_dir().join("disclosure.jsonl"))
                .expect("open"),
            b"not json\n",
        )
        .expect("damage");
        let later = newest_first(5..505);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 495, 건너뜀 5, 손상 복구 1, 실패 없음"
        );
        assert_eq!(outcome.exit, CollectExit::Success);
        assert!(!setup.read("disclosure.jsonl").contains("not json"));
    }

    #[test]
    fn kind_at_its_page_size_in_oldest_first_order_is_a_cap_failure_even_when_it_overlaps() {
        let setup = Setup::new("kind-cap-oldest-first");
        setup.route(KIND_PATH, None, reply(&kind_items(10)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let later: Vec<usize> = (5..505).collect();
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 495, 건너뜀 5, 실패 상한 도달 가능 누락"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
    }

    #[test]
    fn kind_at_its_page_size_with_one_later_item_out_of_order_is_a_cap_failure() {
        let setup = Setup::new("kind-cap-one-out");
        setup.route(KIND_PATH, None, reply(&kind_items(10)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let mut later = newest_first(5..505);
        later.swap(0, 499);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 495, 건너뜀 5, 실패 상한 도달 가능 누락"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
    }

    #[test]
    fn kind_at_its_page_size_rising_once_in_the_middle_is_a_cap_failure() {
        let setup = Setup::new("kind-cap-middle-rise");
        setup.route(KIND_PATH, None, reply(&kind_items(10)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let mut later = newest_first(5..505);
        assert_eq!((later[249], later[250]), (255, 254));
        later.swap(249, 250);
        assert_eq!((later[0], later[499]), (504, 5));
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 495, 건너뜀 5, 실패 상한 도달 가능 누락"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(kind_status(&setup)["state"], "unavailable");
    }

    #[test]
    fn kind_at_its_page_size_without_any_time_is_a_cap_failure() {
        let setup = Setup::new("kind-cap-timeless");
        let timeless =
            kind_items(500).replace("<pubDate>Wed, 09 Dec 2026 09:40:00 +0900</pubDate>", "");
        setup.route(KIND_PATH, None, reply(&timeless));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 0, 건너뜀 500, 시각 없음 500, 실패 상한 도달 가능 누락"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
    }

    #[test]
    fn kind_at_its_page_size_is_a_cap_failure_when_saved_keys_cannot_be_read() {
        let setup = Setup::new("kind-cap-unreadable");
        setup.route(KIND_PATH, None, reply(&kind_items(10)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let file = setup.out_dir().join("disclosure.jsonl");
        std::fs::remove_file(&file).expect("remove");
        std::fs::create_dir_all(&file).expect("blocker");
        let later = newest_first(5..505);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 받음 500, 건너뜀 0, 실패 상한 도달 가능 누락·저장 실패"
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
    }

    #[test]
    fn kind_overlap_is_found_from_saved_disclosures_when_the_state_file_is_lost() {
        let setup = Setup::new("kind-cap-lost-state");
        setup.route(KIND_PATH, None, reply(&kind_items(10)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        std::fs::remove_file(setup.out_dir().join("state.json")).expect("remove");
        let later = newest_first(5..505);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 495, 건너뜀 5, 실패 없음"
        );
        assert_eq!(outcome.exit, CollectExit::Success);
    }

    #[test]
    fn kind_overlap_with_a_dart_receipt_of_the_same_number_does_not_count() {
        let setup = Setup::new("kind-cap-dart");
        let rows = [dart_row("20261209010001", "가나", "005930")];
        setup.route(DART_API_PATH, None, reply(&dart_page(1, 1, &rows)));
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        assert!(
            setup
                .read("disclosure.jsonl")
                .contains("\"id\":\"20261209010001\"")
        );
        let later = newest_first(0..500);
        setup.route(KIND_PATH, None, reply(&kind_numbered(&later)));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "KindDisclosure"),
            "KindDisclosure: 새 항목 500, 건너뜀 0, 실패 상한 도달 가능 누락"
        );
    }

    #[test]
    fn lost_status_catches_up_from_saved_disclosures() {
        let setup = Setup::new("lost-status");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        setup.time.advance(3 * 86_400);
        std::fs::remove_file(setup.out_dir().join("source_status.json")).expect("remove");
        let before = dart_targets(&setup).len();
        let outcome = setup.run(KEYED);
        let second = third_run_targets(&setup, before);
        for day in ["20261209", "20261210", "20261211", "20261212"] {
            assert_eq!(asked_day(&second, day), 1, "{day} {second:?}");
        }
        assert!(line(&outcome, "KindDisclosure").ends_with(", 이전 날 공백 가능"));
    }

    #[test]
    fn lost_status_and_disclosures_say_earlier_gap_on_both_disclosure_lines() {
        let setup = Setup::new("lost-everything");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        setup.time.advance(3 * 86_400);
        std::fs::remove_file(setup.out_dir().join("source_status.json")).expect("remove");
        std::fs::remove_file(setup.out_dir().join("disclosure.jsonl")).expect("remove");
        let outcome = setup.run(KEYED);
        for name in ["KindDisclosure", "DartDisclosureApi"] {
            assert!(
                line(&outcome, name).ends_with(", 이전 날 공백 가능"),
                "{}",
                outcome.stdout
            );
        }
    }

    #[test]
    fn a_run_crossing_midnight_keeps_its_start_day_as_the_catch_up_start() {
        let setup = Setup::new("midnight");
        setup.time.advance(14 * 3600 - 5);
        for page in 1..=3_u32 {
            let rows = [dart_row(&format!("2026120900000{page}"), "가나", "")];
            setup.route(
                DART_API_PATH,
                Some(&format!("page_no={page}&")),
                reply(&dart_page(page, 3, &rows)),
            );
        }
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let elapsed = setup.time.waited_seconds();
        assert!(elapsed > 14 * 3600, "{elapsed}");
        let before = dart_targets(&setup).len();
        setup.time.advance(86_400 - elapsed);
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let next = third_run_targets(&setup, before);
        assert!(asked_day(&next, "20261209") >= 1, "{next:?}");
        assert!(asked_day(&next, "20261210") >= 1, "{next:?}");
    }

    fn dart_rss_on(day: &str, receipt: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><channel><title>DART</title><item><title>(유가)가나 - 보고서</title><link>https://dart.fss.or.kr/dsaf001/main.do?rcpNo={receipt}</link><dc:date>{day}T01:00:00Z</dc:date></item></channel></rss>"
        )
    }

    fn assert_whole_window(asked: &[String]) {
        for day in [
            "20261206", "20261207", "20261208", "20261209", "20261210", "20261211", "20261212",
        ] {
            assert_eq!(asked_day(asked, day), 1, "{day} {asked:?}");
        }
    }

    #[test]
    fn api_without_its_own_success_catches_up_the_whole_window_after_rss_only_runs() {
        let setup = Setup::new("r3-keyfix");
        setup.route(DART_API_PATH, None, failing(401));
        assert_eq!(setup.run(KEYED).exit, CollectExit::LoadPartiallyFailed);
        setup.time.advance(2 * 86_400);
        setup.route(
            DART_RSS_PATH,
            None,
            reply(&dart_rss_on("2026-12-11", "20261211800001")),
        );
        assert_eq!(setup.run(KEYED).exit, CollectExit::LoadPartiallyFailed);
        let rows = [dart_row("20261212000001", "가나", "005930")];
        setup.route(DART_API_PATH, None, reply(&dart_page(1, 1, &rows)));
        let before = dart_targets(&setup).len();
        setup.time.advance(86_400);
        let third = setup.run(KEYED);
        assert_whole_window(&third_run_targets(&setup, before));
        assert!(
            line(&third, "DartDisclosureApi").ends_with(", 이전 날 공백 가능"),
            "{}",
            third.stdout
        );
    }

    #[test]
    fn api_catch_up_ignores_rss_records_when_the_status_file_is_lost() {
        let setup = Setup::new("r3-loststatus");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        setup.time.advance(2 * 86_400);
        setup.route(DART_API_PATH, None, failing(503));
        setup.route(
            DART_RSS_PATH,
            None,
            reply(&dart_rss_on("2026-12-11", "20261211800001")),
        );
        assert_eq!(setup.run(KEYED).exit, CollectExit::LoadPartiallyFailed);
        std::fs::remove_file(setup.out_dir().join("source_status.json")).expect("remove");
        let rows = [dart_row("20261212000001", "가나", "005930")];
        setup.route(DART_API_PATH, None, reply(&dart_page(1, 1, &rows)));
        let before = dart_targets(&setup).len();
        setup.time.advance(86_400);
        let third = setup.run(KEYED);
        assert_whole_window(&third_run_targets(&setup, before));
        assert!(line(&third, "DartDisclosureApi").ends_with(", 이전 날 공백 가능"));
    }

    fn page_of(target: &str) -> Option<u32> {
        target
            .split("page_no=")
            .nth(1)?
            .split('&')
            .next()?
            .parse()
            .ok()
    }

    #[test]
    fn a_day_larger_than_the_budget_resumes_from_the_next_page() {
        let setup = Setup::new("r3-bigday");
        for page in 1..=60_u32 {
            let rows = [dart_row(&format!("202612090{page:05}"), "가나", "")];
            setup.route(
                DART_API_PATH,
                Some(&format!("bgn_de=20261209&end_de=20261209&page_no={page}&")),
                reply(&dart_page(page, 60, &rows)),
            );
        }
        let first = setup.run(KEYED);
        assert_eq!(first.exit, CollectExit::LoadPartiallyFailed);
        let reached = dart_targets(&setup)
            .iter()
            .filter_map(|target| page_of(target))
            .max()
            .expect("pages");
        assert!(reached < 60, "{reached}");
        let before = dart_targets(&setup).len();
        setup.time.advance(3600);
        let second = setup.run(KEYED);
        let asked: Vec<String> = third_run_targets(&setup, before)
            .into_iter()
            .filter(|target| target.contains("bgn_de=20261209&"))
            .collect();
        assert_eq!(
            asked.iter().filter_map(|target| page_of(target)).min(),
            Some(reached + 1),
            "{asked:?}"
        );
        assert!(
            line(&second, "DartDisclosureApi").contains("실패 없음"),
            "{}",
            second.stdout
        );
        let stored = setup.read("disclosure.jsonl");
        for page in 1..=60_u32 {
            assert!(
                stored.contains(&format!("\"id\":\"202612090{page:05}\"")),
                "{page}"
            );
        }
        let third_before = dart_targets(&setup).len();
        setup.time.advance(3600);
        assert_eq!(setup.run(KEYED).exit, CollectExit::LoadPartiallyFailed);
        let restarted: Vec<String> = third_run_targets(&setup, third_before);
        assert_eq!(
            restarted.iter().filter_map(|target| page_of(target)).min(),
            Some(1),
            "{restarted:?}"
        );
    }

    #[test]
    fn a_future_saved_disclosure_day_is_not_a_catch_up_start() {
        let setup = Setup::new("c3-future");
        assert_eq!(setup.run(KEYED).exit, CollectExit::Success);
        let path = setup.out_dir().join("disclosure.jsonl");
        let mut text = std::fs::read_to_string(&path).expect("disclosures");
        text.push_str(
            &json!({"kind": "disclosure", "source": "Kind", "id": "20270109000001",
                    "published_at": "2027-01-09T09:40:00+09:00", "company": "가나", "symbol": null,
                    "title": "[유]가나 기타경영사항",
                    "url": "https://kind.krx.co.kr/common/disclsviewer.do?method=search&acptno=20270109000001"})
            .to_string(),
        );
        text.push('\n');
        std::fs::write(&path, text).expect("future line");
        std::fs::remove_file(setup.out_dir().join("source_status.json")).expect("remove");
        setup.time.advance(3 * 86_400);
        let outcome = setup.run(KEYED);
        assert!(
            line(&outcome, "KindDisclosure").ends_with(", 이전 날 공백 가능"),
            "{}",
            outcome.stdout
        );
    }

    #[test]
    fn maekyung_colon_offset_pub_dates_are_kept_with_their_time() {
        let setup = Setup::new("mk-colon-offset");
        let item = |number: u32, time: &str| {
            format!(
                "<item><title><![CDATA[가상 시황 기사 {number}]]></title><link>https://www.mk.co.kr/news/stock/9999000{number}</link><description><![CDATA[가상 요약]]></description><pubDate>Wed, 09 Dec 2026 {time} +09:00</pubDate></item>"
            )
        };
        let feed = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>매일경제 : 증권</title>{}{}</channel></rss>",
            item(1, "08:10:00"),
            item(2, "08:20:30")
        );
        setup.route("/rss/50200011/", None, reply(&feed));
        let outcome = setup.run(KEYED);
        assert_eq!(
            line(&outcome, "Maekyung"),
            "Maekyung: 새 항목 2, 건너뜀 0, 실패 없음"
        );
        assert_eq!(outcome.exit, CollectExit::Success);
        let news = setup.read("news.jsonl");
        let maekyung: Vec<Value> = news
            .lines()
            .map(|text| serde_json::from_str::<Value>(text).expect("json"))
            .filter(|record| {
                record["url"]
                    .as_str()
                    .is_some_and(|url| url.starts_with("https://www.mk.co.kr/news/stock/"))
            })
            .collect();
        let mut published: Vec<&str> = maekyung
            .iter()
            .map(|record| record["published_at"].as_str().expect("published_at"))
            .collect();
        published.sort_unstable();
        assert_eq!(
            published,
            ["2026-12-09T08:10:00+09:00", "2026-12-09T08:20:30+09:00"]
        );
    }
}
