#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::future::Future;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::SecretValue;
    use broker_toss::{RequestWait, TossEndpoint};
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use notion_sink::{
        DASHBOARD_TITLE, NOTION_VERSION, NotionEndpoint, PaceClock, VIEW_NAMES,
        VIEWS_NOTION_VERSION,
    };
    use serde_json::{Value, json};
    use sources::{SourceEndpoint, SourceWait};
    use stock_collect::cli::CliArgument;
    use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
    use stock_collect::exit::CollectExit;
    use stock_collect::feeds::FeedsRuntime;
    use stock_collect::notion::{ClockUnavailable, CollectPlatform, NotionRuntime, WallClock};
    use stock_collect::toss::TossRuntime;
    use stock_collect::toss_lock::default_lock_path;
    use testkit::{
        FakeNotion, FakeNotionFault, FakeNotionRequest, FakeNotionView, FakeToss, FakeTossReply,
        FakeTrash, FakeViewEcho,
    };

    const CLIENT_ID: &str = "cid-qzxMARKERid-4417";
    const CLIENT_SECRET: &str = "csec-hgfMARKERsecret-9921";
    const ACCESS_TOKEN: &str = "tok-wvuMARKERaccess-5530";
    const NOTION_TOKEN: &str = "ntn_qzxjMARKERnotion0000000000000000000005tgby";
    const DART_KEY: &str = "dartQZXmarker4417key";
    const FRED_KEY: &str = "fredHGFmarker9921key";
    const ACCOUNT_PLAIN: &str = "98765437731";
    const ACCOUNT_SEPARATED: &str = "987-65-437731";
    const OTHER_PLAIN: &str = "55501234568";
    const OTHER_SEPARATED: &str = "555-01-234568";
    const DATA_PAGE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaa0001";
    const TEST_PAGE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbb0002";
    const TOSS_BASE_SECONDS: i64 = 1_774_508_400;
    const FEEDS_BASE_SECONDS: i64 = 1_796_778_000;
    const TABLES: [&str; 8] = [
        "현재 보유",
        "보유 스냅샷",
        "계좌 요약",
        "거래 내역",
        "공시",
        "뉴스",
        "일별 시세",
        "실행 기록",
    ];
    const LEAKS: [&str; 16] = [
        ACCOUNT_PLAIN,
        ACCOUNT_SEPARATED,
        "65-437731",
        "437731",
        "987654",
        "555012",
        OTHER_PLAIN,
        OTHER_SEPARATED,
        "234568",
        CLIENT_ID,
        CLIENT_SECRET,
        ACCESS_TOKEN,
        NOTION_TOKEN,
        DART_KEY,
        FRED_KEY,
        "MARKER",
    ];
    const ACCOUNT_SPELLINGS: [&str; 6] = [
        "987-65-437731",
        "987 65 437731",
        "987.65.437731",
        "987_65_437731",
        "987\u{2013}65\u{2014}437731",
        "＊＊＊＊＊４３７７３１",
    ];

    struct VirtualTime {
        base: i64,
        nanos: AtomicI64,
    }

    impl VirtualTime {
        const fn starting(base: i64) -> Self {
            Self {
                base,
                nanos: AtomicI64::new(0),
            }
        }

        fn advance(&self, duration: Duration) {
            self.nanos.fetch_add(
                i64::try_from(duration.as_nanos()).expect("duration"),
                Ordering::SeqCst,
            );
        }

        fn at(&self) -> Timestamp {
            let nanos = self.nanos.load(Ordering::SeqCst);
            Timestamp::from_parts(
                UnixSeconds::new(
                    self.base
                        .saturating_add(nanos.checked_div(1_000_000_000).expect("div")),
                ),
                Nanosecond::new(u32::try_from(nanos.rem_euclid(1_000_000_000)).expect("nanos")),
                OffsetSeconds::new(0),
            )
            .expect("time")
        }
    }

    impl WallClock for VirtualTime {
        fn read(&self) -> Result<Timestamp, ClockUnavailable> {
            Ok(self.at())
        }
    }

    impl RequestWait for VirtualTime {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(async move { self.advance(duration) })
        }
    }

    impl SourceWait for VirtualTime {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(async move { self.advance(duration) })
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

    #[derive(Clone, Copy)]
    struct Env {
        toss: Option<(&'static str, &'static str)>,
        notion: Option<&'static str>,
    }

    impl EnvSource for Env {
        fn read(&self, variable: CollectEnvVar) -> EnvReading {
            let value = match variable {
                CollectEnvVar::TossClientId => self.toss.map(|(id, _secret)| id),
                CollectEnvVar::TossClientSecret => self.toss.map(|(_id, secret)| secret),
                CollectEnvVar::NotionToken => self.notion,
                CollectEnvVar::DartApiKey => Some(DART_KEY),
                CollectEnvVar::FredApiKey => Some(FRED_KEY),
            };
            value.map_or(EnvReading::Unset, |text| {
                EnvReading::Set(SecretValue::new(text.as_bytes().to_vec()))
            })
        }
    }

    const FULL_ENV: Env = Env {
        toss: Some((CLIENT_ID, CLIENT_SECRET)),
        notion: Some(NOTION_TOKEN),
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = testkit::canonical_temp_dir().expect("temp").join(format!(
                "stock-collect-dashboard-{name}-{}-{}",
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
        home: PathBuf,
        toss_port: u16,
        sources_port: u16,
        notion_port: u16,
        notion_clock: Arc<VirtualTime>,
        view_log: Option<PathBuf>,
    }

    impl CollectPlatform for Platform {
        fn view_log(&self) -> Option<PathBuf> {
            self.view_log.clone()
        }

        fn notion_runtime(&self) -> Option<NotionRuntime> {
            let clock: Arc<dyn WallClock> = Arc::<VirtualTime>::clone(&self.notion_clock);
            Some(NotionRuntime {
                home: Some(self.home.clone()),
                clock,
                pace: Arc::new(VirtualPace::default()),
                endpoint: NotionEndpoint::local(self.notion_port).expect("endpoint"),
            })
        }

        fn toss_runtime(&self) -> Option<TossRuntime> {
            let time = Arc::new(VirtualTime::starting(TOSS_BASE_SECONDS));
            let clock: Arc<dyn WallClock> = Arc::<VirtualTime>::clone(&time);
            let wait: Arc<dyn RequestWait> = time;
            Some(TossRuntime {
                home: Some(self.home.clone()),
                lock_path: Some(default_lock_path(&self.home)),
                clock,
                wait,
                endpoint: TossEndpoint::local(self.toss_port).expect("loopback"),
            })
        }

        fn feeds_runtime(&self) -> Option<FeedsRuntime> {
            let time = Arc::new(VirtualTime::starting(FEEDS_BASE_SECONDS));
            let clock: Arc<dyn WallClock> = Arc::<VirtualTime>::clone(&time);
            let wait: Arc<dyn SourceWait> = time;
            Some(FeedsRuntime {
                home: Some(self.home.clone()),
                clock,
                wait,
                endpoint: SourceEndpoint::local(self.sources_port).expect("loopback"),
            })
        }
    }

    fn ok(body: &Value) -> Vec<FakeTossReply> {
        vec![FakeTossReply::ok(body)]
    }

    fn text_reply(body: &str) -> Vec<FakeTossReply> {
        vec![FakeTossReply {
            status: 200,
            body: body.to_owned(),
            retry_after: None,
        }]
    }

    fn accounts() -> Value {
        json!({"result": [
            {"accountNo": ACCOUNT_PLAIN, "accountSeq": 413_i64, "accountType": "BROKERAGE", "accountNoDisplay": ACCOUNT_SEPARATED},
            {"accountNo": OTHER_PLAIN, "accountSeq": 520_i64, "accountType": "PENSION_SAVINGS", "accountNoDisplay": OTHER_SEPARATED}
        ]})
    }

    fn holding_item(symbol: &str, name: &str, quantity: &str) -> Value {
        json!({"symbol": symbol, "name": name, "marketCountry": "KR", "currency": "KRW", "quantity": quantity, "lastPrice": "72000", "averagePurchasePrice": "65000",
               "marketValue": {"purchaseAmount": "650000", "amount": "720000", "amountAfterCost": "705000"},
               "profitLoss": {"amount": "70000", "amountAfterCost": "55000", "rate": "0.1077", "rateAfterCost": "0.0846"},
               "dailyProfitLoss": {"amount": "10000", "rate": "0.0141"}, "cost": {"commission": "1440", "tax": "13560"}})
    }

    fn holdings(items: &[Value]) -> Value {
        json!({"result": {
            "accountNo": ACCOUNT_SEPARATED,
            "totalPurchaseAmount": {"krw": "1300000", "usd": "0"},
            "marketValue": {"amount": {"krw": "1440000", "usd": "0"}, "amountAfterCost": {"krw": "1410000", "usd": "0"}},
            "profitLoss": {"amount": {"krw": "140000", "usd": "0"}, "amountAfterCost": {"krw": "110000", "usd": "0"}, "rate": "0.1077", "rateAfterCost": "0.0846"},
            "dailyProfitLoss": {"amount": {"krw": "20000", "usd": "0"}, "rate": "0.0141"},
            "items": items
        }})
    }

    fn both_holdings() -> Value {
        holdings(&[
            holding_item("005930", "삼성전자", "10"),
            holding_item("000660", "SK하이닉스", "10"),
        ])
    }

    fn trade(kind: &str, figures: [&str; 3], settlement: [&str; 2]) -> Value {
        let [quantity, price, amount] = figures;
        let [settled, processed] = settlement;
        json!({"transactionType": kind, "marketCountry": "KR", "currency": "KRW", "symbol": "005930",
               "assetClass": "STOCK", "isinCode": "KR7005930003", "quantity": quantity, "filledPrice": price, "amount": amount,
               "commission": "140", "tax": "0", "netAmount": amount, "exchangeRate": null,
               "settlementDate": settled, "settled": true, "transactionTime": processed, "isCancellation": false,
               "accountNo": ACCOUNT_PLAIN})
    }

    fn trade_rows() -> Vec<Value> {
        vec![
            trade(
                "SELL",
                ["10", "71000", "710000"],
                ["2026-03-19", "2026-03-19T06:10:00+09:00"],
            ),
            trade(
                "BUY",
                ["1", "70000", "70000"],
                ["2026-03-18", "2026-03-18T06:10:00+09:00"],
            ),
            trade(
                "BUY",
                ["2", "69000", "138000"],
                ["2026-03-17", "2026-03-17T06:10:00+09:00"],
            ),
        ]
    }

    fn transactions(rows: &[Value]) -> Value {
        json!({"result": {"transactions": rows, "nextCursor": null, "hasNext": false}})
    }

    fn candles() -> Value {
        let candle = |day: &str, price: &str, volume: &str| json!({"timestamp": format!("{day}T00:00:00+09:00"), "openPrice": price, "highPrice": price, "lowPrice": price, "closePrice": price, "volume": volume, "currency": "KRW"});
        json!({"result": {"candles": [
            candle("2026-03-26", "72500", "100"),
            candle("2026-03-25", "72000", "3521000"),
            candle("2026-03-24", "71600", "2984000")
        ], "nextBefore": null}})
    }

    fn session(date: &str) -> Value {
        json!({"date": date, "integrated": {
            "preMarket": {"startTime": format!("{date}T08:00:00+09:00"), "singlePriceAuctionStartTime": format!("{date}T08:50:00+09:00"), "endTime": format!("{date}T09:00:00+09:00")},
            "regularMarket": {"startTime": format!("{date}T09:00:00+09:00"), "singlePriceAuctionStartTime": format!("{date}T15:20:00+09:00"), "endTime": format!("{date}T15:30:00+09:00")},
            "afterMarket": {"startTime": format!("{date}T15:30:00+09:00"), "singlePriceAuctionEndTime": format!("{date}T15:40:00+09:00"), "endTime": format!("{date}T20:00:00+09:00")}
        }})
    }

    fn us_day(date: &str, next: &str) -> Value {
        json!({"date": date,
            "dayMarket": {"startTime": format!("{date}T09:00:00+09:00"), "endTime": format!("{date}T16:50:00+09:00")},
            "preMarket": {"startTime": format!("{date}T17:00:00+09:00"), "endTime": format!("{date}T22:30:00+09:00")},
            "regularMarket": {"startTime": format!("{date}T22:30:00+09:00"), "endTime": format!("{next}T05:00:00+09:00")},
            "afterMarket": {"startTime": format!("{next}T05:00:00+09:00"), "endTime": format!("{next}T07:00:00+09:00")}})
    }

    fn route_toss(fake: &FakeToss) {
        fake.route(
            "POST",
            "/oauth2/token",
            None,
            ok(&json!({"access_token": ACCESS_TOKEN, "token_type": "Bearer", "expires_in": 3600_u32})),
        );
        fake.route("GET", "/api/v1/accounts", None, ok(&accounts()));
        fake.route("GET", "/api/v1/holdings", None, ok(&both_holdings()));
        fake.route(
            "GET",
            "/api/v1/buying-power",
            Some("currency=KRW"),
            ok(&json!({"result": {"currency": "KRW", "cashBuyingPower": "5000000"}})),
        );
        fake.route(
            "GET",
            "/api/v1/buying-power",
            Some("currency=USD"),
            ok(&json!({"result": {"currency": "USD", "cashBuyingPower": "0"}})),
        );
        fake.route(
            "GET",
            "/api/v1/transactions",
            None,
            ok(&transactions(&trade_rows())),
        );
    }

    fn route_market(fake: &FakeToss) {
        fake.route("GET", "/api/v1/candles", None, ok(&candles()));
        fake.route(
            "GET",
            "/api/v1/stocks/all",
            None,
            ok(&json!({"result": []})),
        );
        fake.route(
            "GET",
            "/api/v1/stocks/all",
            Some("market=KOSPI"),
            ok(&json!({"result": [
                {"symbol": "005930", "name": "삼성전자", "securityType": "STOCK", "isCommonShare": true, "isinCode": "KR7005930003"}
            ]})),
        );
        fake.route(
            "GET",
            "/api/v1/stocks",
            None,
            ok(&json!({"result": [
                {"symbol": "005930", "name": "삼성전자", "englishName": "Samsung", "isinCode": "KR7005930003", "market": "KOSPI", "securityType": "STOCK", "isCommonShare": true, "status": "ACTIVE", "currency": "KRW", "sharesOutstanding": "91",
                 "koreanMarketDetail": {"liquidationTrading": false, "nxtSupported": true, "krxTradingSuspended": false, "nxtTradingSuspended": false}}
            ]})),
        );
        fake.route(
            "GET",
            "/api/v1/market-calendar/KR",
            None,
            ok(&json!({"result": {"today": session("2026-03-26"), "previousBusinessDay": session("2026-03-25"), "nextBusinessDay": session("2026-03-27")}})),
        );
        fake.route(
            "GET",
            "/api/v1/market-calendar/US",
            None,
            ok(&json!({"result": {
                "today": us_day("2026-03-26", "2026-03-27"),
                "previousBusinessDay": us_day("2026-03-25", "2026-03-26"),
                "nextBusinessDay": us_day("2026-03-27", "2026-03-28")
            }})),
        );
    }

    fn rss(title: &str, items: &[(String, String, String)]) -> String {
        let body = items
            .iter()
            .map(|(headline, link, date)| {
                format!(
                    "<item><title><![CDATA[{headline}]]></title><link>{link}</link><pubDate>{date}</pubDate><author>삼성전자</author></item>"
                )
            })
            .collect::<Vec<String>>()
            .concat();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>{title}</title>{body}</channel></rss>"
        )
    }

    fn press_items(host: &str) -> Vec<(String, String, String)> {
        vec![
            (
                format!("{host} 기사 1"),
                format!("https://{host}/article/1"),
                String::from("Wed, 09 Dec 2026 08:10:00 +0900"),
            ),
            (
                format!("{host} 기사 2"),
                format!("https://{host}/article/2"),
                String::from("Wed, 09 Dec 2026 08:20:00 +0900"),
            ),
        ]
    }

    fn route_sources(fake: &FakeToss) {
        let kind = rss(
            "KIND",
            &[(
                String::from("[유]삼성전자 영업(잠정)실적(공정공시)"),
                String::from(
                    "https://kind.krx.co.kr/common/disclsviewer.do?method=search&amp;acptno=20261209000749",
                ),
                String::from("Wed, 09 Dec 2026 09:40:00 +0900"),
            )],
        );
        fake.route(
            "GET",
            "/disclosure/rsstodaydistribute.do",
            None,
            text_reply(&kind),
        );
        let dart = json!({"status": "000", "message": "정상", "page_no": 1_u32, "total_page": 1_u32, "total_count": 1_u32,
            "list": [{"corp_cls": "Y", "corp_name": "삼성전자", "corp_code": "00126380", "stock_code": "005930",
                      "report_nm": "영업(잠정)실적(공정공시)", "rcept_no": "20261209800749", "flr_nm": "삼성전자",
                      "rcept_dt": "20261209", "rm": ""}]});
        fake.route("GET", "/api/list.json", None, ok(&dart));
        for (path, host) in [
            ("/feed/finance", "www.hankyung.com"),
            ("/rss/50200011/", "www.mk.co.kr"),
            ("/rss/market.xml", "www.yna.co.kr/market"),
            ("/rss/economy.xml", "www.yna.co.kr/economy"),
            ("/portal/bbs/B0000552/news.rss", "www.bok.or.kr"),
            ("/feeds/press_all.xml", "www.federalreserve.gov"),
        ] {
            fake.route(
                "GET",
                path,
                None,
                text_reply(&rss(host, &press_items(host))),
            );
        }
        fake.route(
            "GET",
            "/fred/series/observations",
            None,
            ok(&json!({"observations": [{"date": "2026-12-01", "value": "6012.34"}]})),
        );
        let entry = |date: &str| {
            format!(
                "<entry><content type=\"application/xml\"><m:properties><d:NEW_DATE m:type=\"Edm.DateTime\">{date}T00:00:00</d:NEW_DATE><d:BC_1MONTH m:type=\"Edm.Double\">4.05</d:BC_1MONTH><d:BC_10YEAR m:type=\"Edm.Double\">4.21</d:BC_10YEAR></m:properties></content></entry>"
            )
        };
        fake.route(
            "GET",
            "/resource-center/data-chart-center/interest-rates/pages/xml",
            None,
            text_reply(&format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><feed xmlns=\"http://www.w3.org/2005/Atom\" xmlns:d=\"http://schemas.microsoft.com/ado/2007/08/dataservices\" xmlns:m=\"http://schemas.microsoft.com/ado/2007/08/dataservices/metadata\"><title>T</title>{}</feed>",
                entry("2026-12-01")
            )),
        );
    }

    struct Setup {
        toss: FakeToss,
        sources: FakeToss,
        notion: FakeNotion,
        scratch: Scratch,
        notion_clock: Arc<VirtualTime>,
        view_log: Option<PathBuf>,
    }

    struct Outcome {
        exit: CollectExit,
        stdout: String,
        stderr: String,
    }

    impl Setup {
        fn new(name: &str) -> Self {
            let toss = FakeToss::start().expect("fake toss");
            route_toss(&toss);
            route_market(&toss);
            let sources = FakeToss::start().expect("fake sources");
            route_sources(&sources);
            let notion = FakeNotion::start(NOTION_TOKEN, &[DATA_PAGE, TEST_PAGE]).expect("notion");
            let scratch = Scratch::new(name);
            let config = scratch.0.join("home/.config/stock-collect/config.toml");
            std::fs::create_dir_all(config.parent().expect("parent")).expect("config dir");
            std::fs::write(
                &config,
                format!("[notion]\ndata_page = \"{DATA_PAGE}\"\ntest_page = \"{TEST_PAGE}\"\n"),
            )
            .expect("config");
            std::fs::create_dir_all(scratch.0.join("home/Library/Application Support"))
                .expect("application support");
            Self {
                toss,
                sources,
                notion,
                scratch,
                notion_clock: Arc::new(VirtualTime::starting(1_797_292_800)),
                view_log: None,
            }
        }

        fn logging_views(mut self) -> Self {
            self.view_log = Some(self.scratch.0.join("view-notes.jsonl"));
            self
        }

        fn home(&self) -> PathBuf {
            self.scratch.0.join("home")
        }

        fn toss_dir(&self) -> PathBuf {
            self.scratch.0.join("out/toss")
        }

        fn feeds_dir(&self) -> PathBuf {
            self.scratch.0.join("out/feeds")
        }

        fn platform(&self) -> Platform {
            Platform {
                home: self.home(),
                toss_port: self.toss.port(),
                sources_port: self.sources.port(),
                notion_port: self.notion.port(),
                notion_clock: Arc::clone(&self.notion_clock),
                view_log: self.view_log.clone(),
            }
        }

        fn run_words(&self, env: Env, words: &[&str]) -> Outcome {
            self.notion_clock.advance(Duration::from_secs(60));
            let arguments: Vec<CliArgument> = words
                .iter()
                .map(|word| CliArgument::new(OsString::from(*word)))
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

        fn sync_with(&self, env: Env, extra: &[&str]) -> Outcome {
            let toss = self.toss_dir();
            let feeds = self.feeds_dir();
            let mut words = vec![
                "sync",
                "--target",
                "test",
                "--toss-dir",
                toss.to_str().expect("utf8"),
                "--feeds-dir",
                feeds.to_str().expect("utf8"),
            ];
            words.extend_from_slice(extra);
            self.run_words(env, &words)
        }

        fn sync(&self) -> Outcome {
            self.sync_with(FULL_ENV, &["--app-stopped"])
        }

        fn every_artifact(&self, outcome: &Outcome) -> Vec<(String, String)> {
            let mut found = vec![
                ("stdout".to_owned(), outcome.stdout.clone()),
                ("stderr".to_owned(), outcome.stderr.clone()),
            ];
            for request in self.notion.requests() {
                found.push((
                    format!("notion {} {}", request.verb, request.path),
                    format!("{} {}", request.path, request.body),
                ));
            }
            for path in files_under(self.scratch.0.clone()) {
                let bytes = std::fs::read(&path).expect("artifact");
                found.push((
                    path.display().to_string(),
                    String::from_utf8_lossy(&bytes).into_owned(),
                ));
            }
            found
        }

        fn assert_nothing_leaked(&self, outcome: &Outcome) {
            assert!(
                self.every_artifact(outcome).len() >= 8,
                "{}",
                self.every_artifact(outcome).len()
            );
            self.assert_no_needles(outcome);
        }

        fn assert_no_needles(&self, outcome: &Outcome) {
            let artifacts = self.every_artifact(outcome);
            let needles: Vec<&str> = LEAKS
                .iter()
                .chain(ACCOUNT_SPELLINGS.iter())
                .copied()
                .collect();
            for (name, text) in &artifacts {
                let leaked: Vec<&&str> = needles
                    .iter()
                    .filter(|needle| text.contains(**needle))
                    .collect();
                assert_eq!(leaked.len(), 0, "{leaked:?} leaked into {name}");
            }
        }

        fn page(&self) -> String {
            let pages: Vec<String> = self
                .notion
                .pages(TEST_PAGE, DASHBOARD_TITLE)
                .into_iter()
                .filter(|(_id, trashed)| *trashed == FakeTrash::Active)
                .map(|(id, _trashed)| id)
                .collect();
            assert_eq!(pages.len(), 1, "{pages:?}");
            pages.into_iter().next().expect("page")
        }

        fn views(&self) -> Vec<FakeNotionView> {
            self.notion.page_views(&self.page())
        }

        fn view_named(&self, name: &str) -> FakeNotionView {
            self.views()
                .into_iter()
                .find(|view| view.name == name)
                .expect("view")
        }

        fn summary(&self) -> String {
            let callouts = self.notion.callouts(&self.page());
            assert_eq!(callouts.len(), 1, "{callouts:?}");
            callouts.into_iter().next().expect("callout")
        }
    }

    fn files_under(root: PathBuf) -> Vec<PathBuf> {
        let mut pending = vec![root];
        let mut files = Vec::new();
        while let Some(dir) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let (dirs, plain): (Vec<PathBuf>, Vec<PathBuf>) = entries
                .map(|entry| entry.expect("entry").path())
                .partition(|path| path.is_dir());
            pending.extend(dirs);
            files.extend(plain);
        }
        files
    }

    fn route_dollar_cash(setup: &Setup) {
        setup.toss.route(
            "GET",
            "/api/v1/buying-power",
            Some("currency=USD"),
            ok(&json!({"result": {"currency": "USD", "cashBuyingPower": "100.5"}})),
        );
        setup.toss.route(
            "GET",
            "/api/v1/exchange-rate",
            None,
            vec![FakeTossReply::status(503, &json!({"error": {"code": "unavailable"}})); 8],
        );
    }

    fn sorted_names(views: &[FakeNotionView]) -> Vec<String> {
        let mut names: Vec<String> = views.iter().map(|view| view.name.clone()).collect();
        names.sort();
        names
    }

    fn expected_names() -> Vec<String> {
        let mut names: Vec<String> = VIEW_NAMES.iter().map(|name| (*name).to_owned()).collect();
        names.sort();
        names
    }

    fn position(
        requests: &[FakeNotionRequest],
        wanted: impl Fn(&FakeNotionRequest) -> bool,
    ) -> usize {
        requests
            .iter()
            .position(wanted)
            .expect("request")
            .saturating_add(1)
    }

    fn assert_clean_run(outcome: &Outcome) {
        assert_eq!(
            outcome.exit,
            CollectExit::Success,
            "{}\n{}",
            outcome.stdout,
            outcome.stderr
        );
        assert_eq!(outcome.stderr, "", "{}", outcome.stderr);
    }

    #[test]
    fn two_syncs_keep_one_page_one_summary_block_and_six_named_views() {
        let setup = Setup::new("twice");
        let first = setup.sync();
        assert_clean_run(&first);
        assert!(
            first.stdout.contains(
                "  대시보드: 요약 블록 갱신, 보기 새로 만든 것 6개, 고친 것 0개, 정리 0개"
            ),
            "{}",
            first.stdout
        );
        let views = setup.views();
        assert_eq!(sorted_names(&views), expected_names());
        let second = setup.sync();
        assert_clean_run(&second);
        assert!(
            second.stdout.contains(
                "  대시보드: 요약 블록 갱신, 보기 새로 만든 것 0개, 고친 것 0개, 정리 0개"
            ),
            "{}",
            second.stdout
        );
        let again = setup.views();
        assert_eq!(again, views);
        assert_eq!(setup.notion.callouts(&setup.page()).len(), 1);
        let logs = setup.notion.active_rows(TEST_PAGE, "실행 기록");
        assert_eq!(logs.len(), 2, "{logs:?}");
        for log in &logs {
            let detail = log.properties["종류별 결과"]["rich_text"][0]["text"]["content"]
                .as_str()
                .expect("detail");
            assert!(
                detail.contains("대시보드: 요약 블록 갱신, 보기"),
                "{detail}"
            );
            assert_eq!(log.properties["결과"]["select"]["name"], "성공");
        }
    }

    #[test]
    fn notion_init_makes_the_page_and_views_without_changing_its_output() {
        let setup = Setup::new("init");
        let init = setup.run_words(FULL_ENV, &["notion-init", "--target", "test"]);
        assert_eq!(init.exit, CollectExit::Success, "{}", init.stderr);
        assert_eq!(init.stdout.trim(), "노션 DB: 새로 만든 것 8개, 있던 것 0개");
        assert_eq!(sorted_names(&setup.views()), expected_names());
        assert!(
            setup.summary().contains("아직 동기화하지 않았습니다."),
            "{}",
            setup.summary()
        );
        assert_clean_run(&setup.sync());
        assert_eq!(sorted_names(&setup.views()), expected_names());
        assert!(
            setup.summary().contains("총자산 6440000원"),
            "{}",
            setup.summary()
        );
    }

    #[test]
    fn views_are_charted_from_the_columns_the_tool_writes() {
        let setup = Setup::new("specs");
        assert_clean_run(&setup.sync());
        let weights = setup.view_named("종목별 비중");
        assert_eq!(weights.kind, "chart");
        assert_eq!(weights.configuration["chart_type"], "donut");
        assert_eq!(weights.configuration["x_axis"]["property_id"], "id-종목");
        assert_eq!(weights.configuration["y_axis"]["aggregator"], "sum");
        assert_eq!(
            weights.configuration["y_axis"]["property_id"],
            "id-평가금액(원)"
        );
        assert_eq!(
            setup.view_named("섹터별 비중").configuration["x_axis"]["property_id"],
            "id-섹터"
        );
        let losses = setup.view_named("종목별 손익");
        assert_eq!(
            losses.configuration["y_axis"]["property_id"],
            "id-원화 손익"
        );
        assert_eq!(losses.configuration["stack_by"]["property_id"], "id-계좌");
        let table = setup.view_named("쏠림 표");
        assert_eq!(table.kind, "table");
        assert_eq!(
            table.sorts,
            json!([{ "property": "총자산 대비 비중(%)", "direction": "descending" }])
        );
        let trend = setup.view_named("총자산·손익 추이");
        assert_eq!(trend.configuration["chart_type"], "line");
        assert_eq!(trend.configuration["x_axis"]["property_id"], "id-날짜");
        assert_eq!(
            trend.configuration["y_axis"]["property_id"],
            "id-총자산(원)"
        );
        let recent = setup.view_named("최근 거래");
        assert_eq!(
            recent.filter,
            json!({ "property": "결제 처리 시각", "date": { "past_month": {} } })
        );
        assert_eq!(
            recent.sorts,
            json!([{ "property": "결제 처리 시각", "direction": "descending" }])
        );
        let source = |name: &str| {
            setup
                .notion
                .view_json(&setup.view_named(name).id)
                .and_then(|found| found["data_source_id"].as_str().map(String::from))
                .expect("source")
        };
        let holdings = source("종목별 비중");
        for name in ["섹터별 비중", "종목별 손익", "쏠림 표"] {
            assert_eq!(source(name), holdings, "{name}");
        }
        let summaries = source("총자산·손익 추이");
        let trades = source("최근 거래");
        assert_ne!(summaries, holdings);
        assert_ne!(trades, holdings);
        assert_ne!(trades, summaries);
    }

    #[test]
    fn views_echoed_with_server_defaults_and_encoded_ids_are_left_alone() {
        let setup = Setup::new("echo");
        setup.notion.echo_views(FakeViewEcho::Decorated);
        let first = setup.sync();
        assert_clean_run(&first);
        assert!(
            first
                .stdout
                .contains("보기 새로 만든 것 6개, 고친 것 0개, 정리 0개"),
            "{}",
            first.stdout
        );
        let echoed = setup
            .notion
            .view_json(&setup.view_named("최근 거래").id)
            .expect("view");
        assert_eq!(echoed["configuration"]["show_legend"], json!(true));
        assert_eq!(echoed["sorts"][0]["type"], "property");
        assert_ne!(echoed["sorts"][0]["property"], "결제 처리 시각");
        let views = setup.views();
        let second = setup.sync();
        assert_clean_run(&second);
        assert!(
            second
                .stdout
                .contains("보기 새로 만든 것 0개, 고친 것 0개, 정리 0개"),
            "{}",
            second.stdout
        );
        assert_eq!(setup.views(), views);
        let patches = setup
            .notion
            .requests()
            .iter()
            .filter(|request| request.verb == "PATCH" && request.path.starts_with("/v1/views/"))
            .count();
        assert_eq!(patches, 0);

        let drifted = setup.view_named("종목별 손익");
        setup
            .notion
            .set_view_configuration(&drifted.id, &json!({"type": "chart", "chart_type": "line"}));
        let third = setup.sync();
        assert_clean_run(&third);
        assert!(
            third
                .stdout
                .contains("보기 새로 만든 것 0개, 고친 것 1개, 정리 0개"),
            "{}",
            third.stdout
        );
        assert_eq!(
            setup.view_named("종목별 손익").configuration["chart_type"],
            "column"
        );
    }

    fn note_lines(setup: &Setup) -> Vec<Value> {
        let path = setup.scratch.0.join("view-notes.jsonl");
        std::fs::read_to_string(path)
            .expect("notes")
            .lines()
            .map(|line| serde_json::from_str(line).expect("note"))
            .collect()
    }

    #[test]
    fn view_notes_are_written_on_request_without_ids_tokens_or_account_numbers() {
        let quiet = Setup::new("notes-off");
        assert_clean_run(&quiet.sync());
        assert!(!quiet.scratch.0.join("view-notes.jsonl").exists());

        let setup = Setup::new("notes").logging_views();
        setup.notion.echo_views(FakeViewEcho::Decorated);
        assert_clean_run(&setup.sync());
        assert_clean_run(&setup.sync());
        let notes = note_lines(&setup);
        assert_eq!(notes.len(), 12, "{notes:?}");
        let results: Vec<&str> = notes
            .iter()
            .map(|note| note["result"].as_str().expect("result"))
            .collect();
        assert_eq!(results[..6], ["created"; 6]);
        assert_eq!(results[6..], ["same"; 6]);
        let names: Vec<String> = notes[6..]
            .iter()
            .map(|note| note["name"].as_str().expect("name").to_owned())
            .collect();
        assert_eq!(names, VIEW_NAMES.map(String::from));
        let donut = &notes[6];
        assert_eq!(donut["kind"], "chart");
        assert_eq!(donut["response"]["configuration"]["chart_type"], "donut");
        let checks = donut["checks"].as_array().expect("checks");
        assert_eq!(checks.len(), 4);
        for check in checks {
            assert_eq!(check["verdict"], "same", "{check}");
        }
        assert_eq!(checks[1]["path"], "/configuration/x_axis/property_id");
        assert_eq!(checks[1]["expected"]["name"], "종목");
        assert_eq!(checks[1]["actual"], "id-%EC%A2%85%EB%AA%A9");

        let text =
            std::fs::read_to_string(setup.scratch.0.join("view-notes.jsonl")).expect("notes");
        let mut hidden: Vec<String> = vec![
            String::from(TEST_PAGE),
            String::from(DATA_PAGE),
            setup.page(),
        ];
        for view in setup.views() {
            hidden.push(view.id.clone());
            hidden.push(view.database.clone());
            hidden.push(view.data_source.clone());
        }
        hidden.extend(
            LEAKS
                .iter()
                .chain(ACCOUNT_SPELLINGS.iter())
                .map(|needle| (*needle).to_owned()),
        );
        for needle in &hidden {
            assert!(!text.contains(needle.as_str()), "{needle} in {text}");
        }
    }

    #[test]
    fn the_rate_line_shows_its_time_in_seoul_minutes() {
        let setup = Setup::new("rate-line");
        setup.toss.route(
            "GET",
            "/api/v1/buying-power",
            Some("currency=USD"),
            ok(&json!({"result": {"currency": "USD", "cashBuyingPower": "100.5"}})),
        );
        setup.toss.route(
            "GET",
            "/api/v1/exchange-rate",
            None,
            ok(&json!({"result": {"baseCurrency": "USD", "quoteCurrency": "KRW", "rate": "1351", "midRate": "1350.5",
                "basisPoint": "0", "rateChangeType": "UP",
                "validFrom": "2026-03-26T00:30:00Z", "validUntil": "2026-03-27T09:00:00+09:00"}})),
        );
        assert_clean_run(&setup.sync());
        let record = summary_record(&setup);
        assert_eq!(record["fx_rate"], "1350.5");
        let block = setup.summary();
        assert!(
            block.contains("환율 1350.5원 · 기준 2026-03-26 09:30 (KST)"),
            "{record} {block}"
        );
        let first = block.lines().next().expect("first line");
        assert!(first.starts_with("마지막 동기화 "), "{first}");
        assert!(first.ends_with(" (KST)"), "{first}");
        assert_eq!(
            first.chars().filter(|letter| *letter == ':').count(),
            1,
            "{first}"
        );
    }

    #[test]
    fn view_requests_alone_carry_the_newer_notion_version() {
        let setup = Setup::new("version");
        assert_clean_run(&setup.sync());
        let requests = setup.notion.requests();
        let mut views = 0_usize;
        for request in &requests {
            let expected = if request.path.starts_with("/v1/views") {
                views = views.saturating_add(1);
                VIEWS_NOTION_VERSION
            } else {
                NOTION_VERSION
            };
            assert_eq!(
                request.notion_version.as_deref(),
                Some(expected),
                "{} {}",
                request.verb,
                request.path
            );
        }
        assert_ne!(views, 0);
        assert_eq!(VIEWS_NOTION_VERSION, "2026-12-01");
    }

    #[test]
    fn a_deleted_view_is_rebuilt_alone_a_copied_block_is_kept_and_drift_is_patched() {
        let setup = Setup::new("repair");
        assert_clean_run(&setup.sync());
        let before = setup.views();
        let kept_weights = setup.view_named("종목별 비중");
        let lost = setup.view_named("종목별 손익");
        let table = setup.view_named("쏠림 표");
        let drifted = setup.view_named("섹터별 비중");
        setup.notion.trash_view_block(&lost.id);
        setup.notion.copy_view_block(&table.id);
        setup.notion.set_view_configuration(
            &drifted.id,
            &json!({"type": "chart", "chart_type": "bar", "x_axis": null}),
        );
        assert_eq!(setup.views().len(), 6);
        let outcome = setup.sync();
        assert_clean_run(&outcome);
        assert!(
            outcome.stdout.contains(
                "  대시보드: 요약 블록 갱신, 보기 새로 만든 것 1개, 고친 것 1개, 정리 0개"
            ),
            "{}",
            outcome.stdout
        );
        let after = setup.views();
        let mut names = expected_names();
        names.push(String::from("쏠림 표"));
        names.sort();
        assert_eq!(sorted_names(&after), names);
        assert_no_trash(&setup);
        assert_eq!(setup.view_named("종목별 비중"), kept_weights);
        assert_eq!(setup.view_named("쏠림 표").id, table.id);
        assert_ne!(setup.view_named("종목별 손익").id, lost.id);
        let repaired = setup.view_named("섹터별 비중");
        assert_eq!(repaired.id, drifted.id);
        assert_eq!(repaired.configuration["chart_type"], "donut");
        assert_eq!(repaired.configuration["x_axis"]["property_id"], "id-섹터");
        assert_eq!(after.len(), before.len().saturating_add(1));
        let third = setup.sync();
        assert!(
            third
                .stdout
                .contains("보기 새로 만든 것 0개, 고친 것 0개, 정리 0개"),
            "{}",
            third.stdout
        );
    }

    fn page_create(request: &FakeNotionRequest) -> bool {
        request.verb == "POST"
            && request.path == "/v1/pages"
            && request.body.contains(DASHBOARD_TITLE)
    }

    #[test]
    fn an_uncertain_page_creation_still_leaves_a_single_page() {
        let probe = Setup::new("page-probe");
        assert_clean_run(&probe.sync());
        let number = position(&probe.notion.requests(), page_create);
        let setup = Setup::new("page-uncertain");
        setup
            .notion
            .inject(number, FakeNotionFault::AfterApply(500));
        let outcome = setup.sync();
        assert_clean_run(&outcome);
        let made = setup
            .notion
            .requests()
            .iter()
            .filter(|request| page_create(request))
            .count();
        assert_eq!(made, 1);
        assert_eq!(setup.notion.pages(TEST_PAGE, DASHBOARD_TITLE).len(), 1);
        assert_eq!(sorted_names(&setup.views()), expected_names());
        assert!(
            setup.summary().contains("총자산 6440000원"),
            "{}",
            setup.summary()
        );
    }

    fn summary_record(setup: &Setup) -> Value {
        let text = std::fs::read_to_string(setup.toss_dir().join("account_summary.jsonl"))
            .expect("summary file");
        let lines: Vec<&str> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        assert_eq!(lines.len(), 1, "{text}");
        serde_json::from_str(lines[0]).expect("summary")
    }

    #[test]
    fn the_summary_block_quotes_that_days_account_summary_record() {
        let setup = Setup::new("block");
        assert_clean_run(&setup.sync());
        let record = summary_record(&setup);
        assert_eq!(record["total_assets_krw"], "6440000");
        assert_eq!(record["total_market_value_krw"], "1440000");
        let block = setup.summary();
        for expected in [
            "계좌 1 · 2026-03-26 기준",
            "총자산 6440000원",
            "총평가금액 1440000원",
            "주문 가능 현금 5000000원",
            "오늘 손익 20000원",
            "평가 손익 140000원",
            "환율 쓰지 않음",
        ] {
            assert!(block.contains(expected), "{expected}: {block}");
        }
        for field in [
            "total_assets_krw",
            "total_market_value_krw",
            "return_rate",
            "hhi",
        ] {
            let value = record[field].as_str().expect("field");
            assert!(block.contains(value), "{field} {value}: {block}");
        }
        assert!(block.starts_with("마지막 동기화 "), "{block}");
        assert!(block.contains(" (KST)"), "{block}");
        let worth: f64 = setup
            .notion
            .active_rows(TEST_PAGE, "현재 보유")
            .iter()
            .map(|row| {
                row.properties["평가금액(원)"]["number"]
                    .as_f64()
                    .expect("worth")
            })
            .sum();
        let total = setup.notion.active_rows(TEST_PAGE, "계좌 요약")[0].properties
            ["총평가금액(원)"]["number"]
            .as_f64()
            .expect("total");
        assert!((worth - total).abs() < 0.5_f64, "{worth} {total}");
        assert!((total - 1_440_000.0_f64).abs() < 0.5_f64, "{total}");
    }

    #[test]
    fn refused_view_calls_fail_only_the_view_step_and_exit_nine() {
        let setup = Setup::new("refused");
        setup.notion.refuse_views(Some(400));
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}\n{}",
            outcome.stdout,
            outcome.stderr
        );
        assert_eq!(outcome.exit.status().as_u8(), 9);
        assert!(
            outcome
                .stderr
                .contains("대시보드 보기를 만들지 못했습니다."),
            "{}",
            outcome.stderr
        );
        assert_eq!(setup.views().len(), 0);
        assert!(
            setup.summary().contains("총자산 6440000원"),
            "{}",
            setup.summary()
        );
        for title in ["현재 보유", "계좌 요약", "거래 내역", "뉴스"] {
            assert!(
                !setup.notion.active_rows(TEST_PAGE, title).is_empty(),
                "{title}"
            );
        }
        let logs = setup.notion.active_rows(TEST_PAGE, "실행 기록");
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].properties["결과"]["select"]["name"], "일부 실패");
        let detail = logs[0].properties["종류별 결과"]["rich_text"][0]["text"]["content"]
            .as_str()
            .expect("detail");
        assert!(
            detail.contains("대시보드: 요약 블록 갱신, 보기 만들지 못함"),
            "{detail}"
        );

        setup.notion.refuse_views(None);
        let healed = setup.sync();
        assert_clean_run(&healed);
        assert_eq!(sorted_names(&setup.views()), expected_names());
    }

    #[test]
    fn notion_init_reports_refused_views_and_still_makes_tables_and_the_page() {
        let setup = Setup::new("init-refused");
        setup.notion.refuse_views(Some(403));
        let init = setup.run_words(FULL_ENV, &["notion-init", "--target", "test"]);
        assert_eq!(init.exit, CollectExit::NotionFailed, "{}", init.stderr);
        assert_eq!(init.exit.status().as_u8(), 8);
        assert_eq!(init.stdout.trim(), "노션 DB: 새로 만든 것 8개, 있던 것 0개");
        assert!(
            init.stderr.contains("대시보드 보기를 만들지 못했습니다."),
            "{}",
            init.stderr
        );
        assert_eq!(setup.notion.database_titles(TEST_PAGE).len(), TABLES.len());
        assert_eq!(setup.views().len(), 0);
        assert_eq!(setup.notion.callouts(&setup.page()).len(), 1);
    }

    #[test]
    fn no_account_number_reaches_the_page_the_block_the_views_or_any_request() {
        let setup = Setup::new("leak");
        let first = setup.sync();
        assert_clean_run(&first);
        setup.assert_nothing_leaked(&first);
        let second = setup.sync();
        assert_clean_run(&second);
        setup.assert_nothing_leaked(&second);
        let mut shown = vec![setup.summary(), String::from(DASHBOARD_TITLE)];
        shown.extend(setup.views().into_iter().map(|view| view.name));
        assert_eq!(shown.len(), 8);
        let needles: Vec<&str> = LEAKS
            .iter()
            .chain(ACCOUNT_SPELLINGS.iter())
            .copied()
            .collect();
        for text in &shown {
            for needle in &needles {
                assert!(!text.contains(needle), "{needle} leaked into {text}");
            }
        }
        let dashboard_calls = setup
            .notion
            .requests()
            .into_iter()
            .filter(|request| {
                request.path.starts_with("/v1/views") || request.path.starts_with("/v1/blocks/")
            })
            .count();
        assert_ne!(dashboard_calls, 0);
    }

    #[test]
    fn table_lookups_ignore_the_linked_tables_on_the_dashboard_page() {
        let setup = Setup::new("lookup");
        assert_clean_run(&setup.sync());
        assert_clean_run(&setup.sync());
        assert_eq!(setup.notion.database_titles(TEST_PAGE).len(), TABLES.len());
        for title in TABLES {
            assert_eq!(setup.notion.databases(TEST_PAGE, title).len(), 1, "{title}");
        }
        let toss = setup.toss_dir();
        let load = setup.run_words(
            FULL_ENV,
            &[
                "notion-load",
                "--target",
                "test",
                "--from",
                toss.to_str().expect("utf8"),
            ],
        );
        assert_eq!(load.exit, CollectExit::Success, "{}", load.stderr);
        assert!(
            !load.stderr.contains("같은 제목의 노션 DB"),
            "{}",
            load.stderr
        );
        assert!(!load.stdout.contains("대시보드"), "{}", load.stdout);
        let init = setup.run_words(FULL_ENV, &["notion-init", "--target", "test"]);
        assert_eq!(init.exit, CollectExit::Success, "{}", init.stderr);
        assert_eq!(init.stdout.trim(), "노션 DB: 새로 만든 것 0개, 있던 것 8개");
        assert_eq!(sorted_names(&setup.views()), expected_names());
    }

    #[test]
    fn an_account_left_incomplete_shows_why_and_the_date_of_the_kept_values() {
        let setup = Setup::new("stale");
        assert_clean_run(&setup.sync());
        assert!(
            setup.summary().contains("계좌 1 · 2026-03-26 기준"),
            "{}",
            setup.summary()
        );
        route_dollar_cash(&setup);
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stdout
        );
        let block = setup.summary();
        assert!(
            block.contains("계좌 1 · 이번 실행 갱신 못 함(환율 없음) · 앞 값 2026-03-26 기준"),
            "{block}"
        );
        assert!(block.contains("총자산 6440000원"), "{block}");
        assert!(!outcome.stderr.contains("대시보드"), "{}", outcome.stderr);
    }

    #[test]
    fn a_first_incomplete_run_says_there_are_no_kept_values() {
        let setup = Setup::new("stale-first");
        route_dollar_cash(&setup);
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stdout
        );
        let block = setup.summary();
        assert!(
            block.contains("계좌 1 · 이번 실행 갱신 못 함(환율 없음) · 앞 값 없음"),
            "{block}"
        );
        assert!(!block.contains("총자산"), "{block}");
    }

    fn view_create(request: &FakeNotionRequest) -> bool {
        request.verb == "POST" && request.path == "/v1/views"
    }

    fn view_listing(request: &FakeNotionRequest) -> bool {
        request.verb == "GET" && request.path.starts_with("/v1/views?")
    }

    fn block_patch(request: &FakeNotionRequest) -> bool {
        request.verb == "PATCH"
            && request.path.starts_with("/v1/blocks/")
            && !request.path.ends_with("/children")
    }

    #[test]
    fn rate_limits_and_server_errors_on_view_calls_are_retried_as_before() {
        let probe = Setup::new("retry-probe");
        assert_clean_run(&probe.sync());
        let requests = probe.notion.requests();
        let listing = position(&requests, view_listing);
        let first_view = position(&requests, view_create);
        assert!(listing < first_view, "{listing} {first_view}");

        let setup = Setup::new("retry");
        setup.notion.inject(listing, FakeNotionFault::Status(503));
        setup.notion.inject(
            first_view.saturating_add(1),
            FakeNotionFault::RateLimited(Some(1)),
        );
        let outcome = setup.sync();
        assert_clean_run(&outcome);
        assert_eq!(sorted_names(&setup.views()), expected_names());
        assert_eq!(setup.views().len(), VIEW_NAMES.len());
        assert!(
            setup.summary().contains("총자산 6440000원"),
            "{}",
            setup.summary()
        );
        let retried = setup.notion.requests();
        assert_eq!(
            retried
                .iter()
                .filter(|request| view_create(request))
                .count(),
            VIEW_NAMES.len().saturating_add(1)
        );
    }

    #[test]
    fn a_summary_block_that_keeps_failing_is_given_up_after_the_usual_retries() {
        let probe = Setup::new("block-probe");
        assert_clean_run(&probe.sync());
        let before = probe.notion.requests().len();
        assert_clean_run(&probe.sync());
        let later: Vec<FakeNotionRequest> =
            probe.notion.requests().into_iter().skip(before).collect();
        let offset = position(&later, block_patch);

        let setup = Setup::new("block-fail");
        assert_clean_run(&setup.sync());
        let start = setup.notion.requests().len();
        assert_eq!(start, before);
        let target = start.saturating_add(offset);
        for attempt in 0..3_usize {
            setup
                .notion
                .inject(target.saturating_add(attempt), FakeNotionFault::Status(503));
        }
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}\n{}",
            outcome.stdout,
            outcome.stderr
        );
        assert!(
            outcome
                .stderr
                .contains("대시보드 요약 블록을 고치지 못했습니다."),
            "{}",
            outcome.stderr
        );
        let patches = setup
            .notion
            .requests()
            .into_iter()
            .skip(start)
            .filter(block_patch)
            .count();
        assert_eq!(patches, 3);
        assert_eq!(setup.notion.callouts(&setup.page()).len(), 1);
        assert_eq!(setup.notion.active_rows(TEST_PAGE, "현재 보유").len(), 2);
    }

    const STABLE: &str = "  대시보드: 요약 블록 갱신, 보기 새로 만든 것 0개, 고친 것 0개, 정리 0개";

    fn assert_stable(outcome: &Outcome) {
        assert_clean_run(outcome);
        assert!(outcome.stdout.contains(STABLE), "{}", outcome.stdout);
    }

    fn block_append(request: &FakeNotionRequest) -> bool {
        request.verb == "PATCH"
            && request.path.starts_with("/v1/blocks/")
            && request.path.ends_with("/children")
    }

    #[test]
    fn view_notes_leave_out_filters_that_hold_account_numbers() {
        let setup = Setup::new("notes-filter").logging_views();
        assert_clean_run(&setup.sync());
        let trades = setup.view_named("최근 거래");
        setup.notion.set_view_filter(
            &trades.id,
            &json!({ "and": [
                { "property": "계좌", "number": { "equals": 98_765_437_731_u64 } },
                { "property": "메모", "rich_text": { "contains": ACCOUNT_SEPARATED } },
                { "property": "메모", "rich_text": { "contains": ACCOUNT_PLAIN } }
            ] }),
        );
        assert_stable(&setup.sync());
        let text =
            std::fs::read_to_string(setup.scratch.0.join("view-notes.jsonl")).expect("notes");
        for needle in ACCOUNT_SPELLINGS {
            assert_eq!(text.matches(needle).count(), 0, "{needle} in {text}");
        }
        let notes = note_lines(&setup);
        let last = notes.last().expect("note");
        assert_eq!(last["name"], "최근 거래");
        assert_eq!(last["result"], "same");
        assert!(last["response"].get("filter").is_none(), "{last}");
        let filter = last["checks"]
            .as_array()
            .expect("checks")
            .iter()
            .find(|check| check["path"] == "/filter")
            .expect("filter check");
        assert_eq!(filter["actual"], "filled", "{filter}");
    }

    #[test]
    fn a_user_callout_above_the_summary_is_left_as_written() {
        let setup = Setup::new("user-top");
        assert_clean_run(&setup.sync());
        let page = setup.page();
        setup
            .notion
            .add_user_callout_first(&page, "내 메모: 매주 금요일 점검");
        assert_clean_run(&setup.sync());
        let callouts = setup.notion.callouts(&page);
        assert_eq!(callouts.len(), 2, "{callouts:?}");
        assert_eq!(callouts[0], "내 메모: 매주 금요일 점검");
        assert!(callouts[1].starts_with("마지막 동기화 "), "{}", callouts[1]);
        assert!(callouts[1].contains("총자산 6440000원"), "{}", callouts[1]);
    }

    #[test]
    fn a_deleted_summary_is_appended_anew_below_a_user_callout_that_stays() {
        let setup = Setup::new("user-below");
        assert_clean_run(&setup.sync());
        let page = setup.page();
        let ours = setup.notion.callout_blocks(&page);
        assert_eq!(ours.len(), 1, "{ours:?}");
        setup.notion.add_user_callout_last(&page, "내 메모");
        setup.notion.delete_block(&ours[0].0);
        assert_clean_run(&setup.sync());
        let callouts = setup.notion.callouts(&page);
        assert_eq!(callouts.len(), 2, "{callouts:?}");
        assert_eq!(callouts[0], "내 메모");
        assert!(callouts[1].starts_with("마지막 동기화 "), "{}", callouts[1]);
        assert_clean_run(&setup.sync());
        let again = setup.notion.callouts(&page);
        assert_eq!(again.len(), 2, "{again:?}");
        assert_eq!(again[0], "내 메모");
    }

    #[test]
    fn an_uncertain_summary_append_leaves_a_single_summary() {
        let probe = Setup::new("append-probe");
        assert_clean_run(&probe.sync());
        let probe_page = probe.page();
        let block = probe.notion.callout_blocks(&probe_page);
        probe.notion.delete_block(&block[0].0);
        assert_clean_run(&probe.sync());
        let number = position(&probe.notion.requests(), block_append);

        let setup = Setup::new("append-uncertain");
        assert_clean_run(&setup.sync());
        let page = setup.page();
        let first = setup.notion.callout_blocks(&page);
        setup.notion.delete_block(&first[0].0);
        setup
            .notion
            .inject(number, FakeNotionFault::AfterApply(500));
        assert_clean_run(&setup.sync());
        let appends = setup
            .notion
            .requests()
            .iter()
            .filter(|request| block_append(request))
            .count();
        assert_eq!(appends, 1);
        assert!(
            setup.summary().contains("총자산 6440000원"),
            "{}",
            setup.summary()
        );
    }

    #[test]
    fn a_view_moved_into_columns_on_the_page_is_still_ours() {
        let setup = Setup::new("columns");
        assert_clean_run(&setup.sync());
        let moved = setup.view_named("종목별 손익");
        setup.notion.nest_view_block(&moved.id, 2);
        assert_stable(&setup.sync());
        assert_eq!(setup.view_named("종목별 손익"), moved);
        assert_eq!(setup.views().len(), VIEW_NAMES.len());
        assert!(
            setup.notion.requests().iter().any(block_lookup),
            "no block lookups"
        );
    }

    #[test]
    fn a_same_name_view_of_another_kind_is_left_alone_and_a_chart_is_made_beside_it() {
        let setup = Setup::new("retyped");
        assert_clean_run(&setup.sync());
        let weights = setup.view_named("종목별 비중");
        setup
            .notion
            .retype_view(&weights.id, "table", &json!({ "type": "table" }));
        let outcome = setup.sync();
        assert_clean_run(&outcome);
        assert!(
            outcome.stdout.contains(
                "  대시보드: 요약 블록 갱신, 보기 새로 만든 것 1개, 고친 것 0개, 정리 0개"
            ),
            "{}",
            outcome.stdout
        );
        let named: Vec<FakeNotionView> = setup
            .views()
            .into_iter()
            .filter(|view| view.name == "종목별 비중")
            .collect();
        assert_eq!(named.len(), 2, "{named:?}");
        let kept = named
            .iter()
            .find(|view| view.id == weights.id)
            .expect("kept");
        assert_eq!(kept.kind, "table");
        assert_eq!(kept.configuration, json!({ "type": "table" }));
        assert!(named.iter().any(|view| view.kind == "chart"), "{named:?}");
        assert_stable(&setup.sync());
    }

    #[test]
    fn an_uncertain_view_creation_still_leaves_six_views() {
        let probe = Setup::new("view-probe");
        assert_clean_run(&probe.sync());
        let number = position(&probe.notion.requests(), view_create);
        let setup = Setup::new("view-uncertain");
        setup
            .notion
            .inject(number, FakeNotionFault::AfterApply(500));
        assert_clean_run(&setup.sync());
        assert_eq!(sorted_names(&setup.views()), expected_names());
        assert_eq!(setup.views().len(), VIEW_NAMES.len());
        let made = setup
            .notion
            .requests()
            .iter()
            .filter(|request| view_create(request))
            .count();
        assert_eq!(made, VIEW_NAMES.len());
        assert_stable(&setup.sync());
    }

    #[test]
    fn a_same_name_view_on_another_page_is_left_alone() {
        let setup = Setup::new("other-page");
        assert_clean_run(&setup.sync());
        let other = setup.notion.add_child_page(TEST_PAGE, "내 정리");
        let table = setup.view_named("쏠림 표");
        setup.notion.copy_view_block_onto(&table.id, &other);
        let copied = setup.notion.page_views(&other);
        assert_eq!(copied.len(), 1, "{copied:?}");
        setup.notion.set_view_configuration(
            &copied[0].id,
            &json!({ "type": "table", "wrap_cells": true }),
        );
        let before = setup.notion.page_views(&other);
        assert_stable(&setup.sync());
        assert_eq!(setup.notion.page_views(&other), before);
        assert_eq!(setup.view_named("쏠림 표"), table);
    }

    #[test]
    fn a_view_without_a_name_is_skipped_without_failing_the_survey() {
        let setup = Setup::new("nameless");
        assert_clean_run(&setup.sync());
        let table = setup.view_named("쏠림 표");
        setup.notion.add_nameless_view(&table.id);
        assert_stable(&setup.sync());
        assert_eq!(setup.view_named("쏠림 표"), table);
        let nameless = setup
            .views()
            .into_iter()
            .filter(|view| view.name.is_empty())
            .count();
        assert_eq!(nameless, 1);
    }

    fn assert_no_trash(setup: &Setup) {
        let trashing: Vec<String> = setup
            .notion
            .requests()
            .iter()
            .filter(|request| request.body.contains("in_trash"))
            .map(|request| format!("{} {}", request.verb, request.path))
            .collect();
        assert_eq!(trashing.len(), 0, "{trashing:?}");
        for title in ["현재 보유", "계좌 요약", "거래 내역"] {
            let tables = setup.notion.databases(TEST_PAGE, title);
            assert_eq!(tables.len(), 1, "{title} {tables:?}");
            assert_eq!(tables[0].1, FakeTrash::Active, "{title}");
        }
    }

    fn block_lookup(request: &FakeNotionRequest) -> bool {
        let route = request
            .path
            .split_once('?')
            .map_or(request.path.as_str(), |(route, _query)| route);
        request.verb == "GET" && route.starts_with("/v1/blocks/") && !route.ends_with("/children")
    }

    #[test]
    fn a_duplicate_inside_one_linked_table_is_deleted_and_separate_copies_are_kept() {
        let setup = Setup::new("duplicates");
        assert_clean_run(&setup.sync());
        let table = setup.view_named("쏠림 표");
        let weights = setup.view_named("종목별 비중");
        setup.notion.copy_view_in_place(&table.id);
        setup.notion.copy_view_block(&weights.id);
        let outcome = setup.sync();
        assert_clean_run(&outcome);
        assert!(
            outcome.stdout.contains(
                "  대시보드: 요약 블록 갱신, 보기 새로 만든 것 0개, 고친 것 0개, 정리 1개"
            ),
            "{}",
            outcome.stdout
        );
        let deletes: Vec<FakeNotionRequest> = setup
            .notion
            .requests()
            .into_iter()
            .filter(|request| request.verb == "DELETE")
            .collect();
        assert_eq!(deletes.len(), 1, "{deletes:?}");
        assert!(deletes[0].path.starts_with("/v1/views/"), "{deletes:?}");
        let tables: Vec<FakeNotionView> = setup
            .views()
            .into_iter()
            .filter(|view| view.name == "쏠림 표")
            .collect();
        assert_eq!(tables, vec![table]);
        let charts = setup
            .views()
            .into_iter()
            .filter(|view| view.name == "종목별 비중")
            .count();
        assert_eq!(charts, 2);
        assert_no_trash(&setup);
        assert_stable(&setup.sync());
        assert_no_trash(&setup);
    }

    #[test]
    fn views_of_trashed_linked_tables_are_not_ours_even_when_listed() {
        let setup = Setup::new("trashed-listed");
        setup.notion.list_views_of_trashed_databases();
        assert_clean_run(&setup.sync());
        let lost = setup.view_named("종목별 손익");
        setup.notion.trash_view_block(&lost.id);
        let outcome = setup.sync();
        assert_clean_run(&outcome);
        assert!(
            outcome.stdout.contains(
                "  대시보드: 요약 블록 갱신, 보기 새로 만든 것 1개, 고친 것 0개, 정리 0개"
            ),
            "{}",
            outcome.stdout
        );
        let rebuilt = setup.view_named("종목별 손익");
        assert_ne!(rebuilt.id, lost.id);
        assert_eq!(sorted_names(&setup.views()), expected_names());
        assert_stable(&setup.sync());
        assert_stable(&setup.sync());
    }

    #[test]
    fn a_view_three_blocks_deep_is_ours_and_four_deep_is_not() {
        let setup = Setup::new("depth-three");
        assert_clean_run(&setup.sync());
        let deep = setup.view_named("종목별 손익");
        setup.notion.nest_view_block(&deep.id, 3);
        let before = setup.notion.requests().len();
        assert_stable(&setup.sync());
        let lookups = setup
            .notion
            .requests()
            .iter()
            .skip(before)
            .filter(|request| block_lookup(request))
            .count();
        assert_eq!(lookups, 3);
        assert_eq!(setup.view_named("종목별 손익"), deep);

        let deeper = Setup::new("depth-four");
        assert_clean_run(&deeper.sync());
        let buried = deeper.view_named("종목별 손익");
        deeper.notion.nest_view_block(&buried.id, 4);
        let start = deeper.notion.requests().len();
        let outcome = deeper.sync();
        assert_clean_run(&outcome);
        assert!(
            outcome.stdout.contains(
                "  대시보드: 요약 블록 갱신, 보기 새로 만든 것 1개, 고친 것 0개, 정리 0개"
            ),
            "{}",
            outcome.stdout
        );
        let deeper_lookups = deeper
            .notion
            .requests()
            .iter()
            .skip(start)
            .filter(|request| block_lookup(request))
            .count();
        assert_eq!(deeper_lookups, 3);
        let named: Vec<FakeNotionView> = deeper
            .views()
            .into_iter()
            .filter(|view| view.name == "종목별 손익")
            .collect();
        assert_eq!(named.len(), 2, "{named:?}");
        assert!(named.contains(&buried), "{named:?}");
        assert_no_trash(&deeper);
    }

    #[test]
    fn view_notes_hide_free_text_in_view_settings() {
        let setup = Setup::new("notes-caption").logging_views();
        assert_clean_run(&setup.sync());
        let weights = setup.view_named("종목별 비중");
        let mut configuration = weights.configuration.clone();
        configuration["caption"] = json!(format!("계좌 {ACCOUNT_SEPARATED}"));
        setup
            .notion
            .set_view_configuration(&weights.id, &configuration);
        assert_stable(&setup.sync());
        let notes = note_lines(&setup);
        let last = notes
            .iter()
            .rev()
            .find(|note| note["name"] == "종목별 비중")
            .expect("note");
        assert_eq!(last["result"], "same");
        assert_eq!(last["response"]["configuration"]["caption"], "<글자>");
        assert_eq!(last["response"]["configuration"]["chart_type"], "donut");
        let text =
            std::fs::read_to_string(setup.scratch.0.join("view-notes.jsonl")).expect("notes");
        for piece in ["987-65", "437731", "65-4", "<숫자>"]
            .into_iter()
            .chain(ACCOUNT_SPELLINGS)
        {
            assert_eq!(text.matches(piece).count(), 0, "{piece} in {text}");
        }
    }

    #[test]
    fn a_copied_block_given_another_tab_is_still_kept() {
        let setup = Setup::new("copy-tab");
        assert_clean_run(&setup.sync());
        let table = setup.view_named("쏠림 표");
        setup.notion.copy_view_block(&table.id);
        assert_stable(&setup.sync());
        let copy = setup
            .views()
            .into_iter()
            .find(|view| view.name == "쏠림 표" && view.id != table.id)
            .expect("copy");
        setup.notion.add_nameless_view(&copy.id);
        assert_stable(&setup.sync());
        let tables: Vec<String> = setup
            .views()
            .into_iter()
            .filter(|view| view.name == "쏠림 표")
            .map(|view| view.id)
            .collect();
        assert_eq!(tables.len(), 2, "{tables:?}");
        assert!(tables.contains(&copy.id), "{tables:?}");
        assert!(tables.contains(&table.id), "{tables:?}");
        assert_no_trash(&setup);
    }
}
