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
    use notion_sink::{NotionEndpoint, PaceClock};
    use serde_json::{Value, json};
    use sources::{SourceEndpoint, SourceWait};
    use stock_collect::cli::{CliArgument, CliError, Command, ReportOptions, parse_args};
    use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
    use stock_collect::exit::CollectExit;
    use stock_collect::feeds::FeedsRuntime;
    use stock_collect::notion::{ClockUnavailable, CollectPlatform, NotionRuntime, WallClock};
    use stock_collect::toss::TossRuntime;
    use stock_collect::toss_lock::default_lock_path;
    use testkit::{FakeNotion, FakeToss, FakeTossReply};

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
                "stock-collect-report-{name}-{}-{}",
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
    }

    impl CollectPlatform for Platform {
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

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum News {
        Clean,
        MentionsAccount,
    }

    fn press_items(host: &str, news: News) -> Vec<(String, String, String)> {
        let mut items = vec![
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
        ];
        if news == News::MentionsAccount && host == "www.hankyung.com" {
            for (index, spelling) in ACCOUNT_SPELLINGS.iter().enumerate() {
                items.push((
                    format!("계좌 {spelling} 관련 기사"),
                    format!("https://{host}/article/acct-{index}"),
                    String::from("Wed, 09 Dec 2026 08:30:00 +0900"),
                ));
            }
            items.push((
                String::from("링크에만 번호가 있는 기사"),
                format!("https://{host}/article/98765437731"),
                String::from("Wed, 09 Dec 2026 08:40:00 +0900"),
            ));
        }
        items
    }

    fn route_sources(fake: &FakeToss, news: News) {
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
                text_reply(&rss(host, &press_items(host, news))),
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
    }

    struct Outcome {
        exit: CollectExit,
        stdout: String,
        stderr: String,
    }

    impl Setup {
        fn new(name: &str, news: News) -> Self {
            let toss = FakeToss::start().expect("fake toss");
            route_toss(&toss);
            route_market(&toss);
            let sources = FakeToss::start().expect("fake sources");
            route_sources(&sources, news);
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
            }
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

    fn words(list: &[&str]) -> Vec<CliArgument> {
        list.iter()
            .map(|word| CliArgument::new(OsString::from(*word)))
            .collect()
    }

    const WRITE_FAILED_NOTICE: &str = "실행 보고(last_sync.json)를 쓰지 못했습니다.";

    struct NoEnv;

    impl EnvSource for NoEnv {
        fn read(&self, variable: CollectEnvVar) -> EnvReading {
            panic!("report must not read {variable}")
        }
    }

    fn report_path(setup: &Setup) -> PathBuf {
        setup
            .home()
            .join(".local/state/stock-collect/last_sync.json")
    }

    fn report_of(setup: &Setup) -> Value {
        let text = std::fs::read_to_string(report_path(setup)).expect("report file");
        serde_json::from_str(&text).expect("report json")
    }

    fn show(setup: &Setup, extra: &[&str]) -> Outcome {
        let mut list = vec!["report"];
        list.extend_from_slice(extra);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let exit = stock_collect::run_with(
            &words(&list),
            (&NoEnv, &setup.platform()),
            &mut stdout,
            &mut stderr,
        );
        Outcome {
            exit,
            stdout: String::from_utf8(stdout).expect("stdout"),
            stderr: String::from_utf8(stderr).expect("stderr"),
        }
    }

    fn section<'text>(stdout: &'text str, from: &str, until: &str) -> Vec<&'text str> {
        stdout
            .lines()
            .skip_while(|line| *line != from)
            .skip(1)
            .take_while(|line| !line.starts_with(until))
            .collect()
    }

    fn number(text: &str) -> u64 {
        text.parse().expect("number")
    }

    enum Piece<'text> {
        Added(&'text str),
        Received(&'text str),
        Skipped(&'text str),
        Failed(&'text str),
        Note(&'text str, &'text str),
        Remark,
    }

    fn piece_kind(piece: &str) -> Piece<'_> {
        piece
            .strip_prefix("새 항목 ")
            .map(Piece::Added)
            .or_else(|| piece.strip_prefix("받음 ").map(Piece::Received))
            .or_else(|| piece.strip_prefix("건너뜀 ").map(Piece::Skipped))
            .or_else(|| piece.strip_prefix("실패 ").map(Piece::Failed))
            .or_else(|| {
                piece
                    .rsplit_once(' ')
                    .filter(|(_label, count)| count.chars().all(|letter| letter.is_ascii_digit()))
                    .map(|(label, count)| Piece::Note(label, count))
            })
            .unwrap_or(Piece::Remark)
    }

    fn source_expectation(line: &str) -> Value {
        let (source, rest) = line.split_once(": ").expect("source line");
        let mut added = Value::Null;
        let mut received = Value::Null;
        let mut skipped = Value::Null;
        let mut notes = Vec::new();
        let mut failures = Vec::new();
        let mut remarks = Vec::new();
        for piece in rest.split(", ") {
            match piece_kind(piece) {
                Piece::Added(value) => added = json!(number(value)),
                Piece::Received(value) => received = json!(number(value)),
                Piece::Skipped(value) => skipped = json!(number(value)),
                Piece::Failed("없음") => {}
                Piece::Failed(value) => failures.extend(value.split('·').map(|name| json!(name))),
                Piece::Note(label, count) => {
                    notes.push(json!({"label": label, "count": number(count)}));
                }
                Piece::Remark => remarks.push(json!(piece)),
            }
        }
        json!({"source": source, "line": line, "added": added, "received": received,
               "skipped": skipped, "notes": notes, "failures": failures, "remarks": remarks})
    }

    fn table_expectation(line: &str) -> Value {
        let (table, rest) = line.trim_start().split_once(": ").expect("table line");
        let values: Vec<u64> = rest
            .split(", ")
            .map(|piece| number(piece.rsplit_once(' ').expect("count").1))
            .collect();
        let [added, updated, skipped, failed, archived, deduplicated] =
            values.as_slice().try_into().expect("six counts");
        json!({"table": table, "added": added, "updated": updated, "skipped": skipped,
               "failed": failed, "archived": archived, "deduplicated": deduplicated})
    }

    fn assert_matches_stdout(report: &Value, outcome: &Outcome) {
        let toss: Vec<Value> = section(
            &outcome.stdout,
            "토스 수집 결과",
            "공시·뉴스·거시 수집 결과",
        )
        .into_iter()
        .map(source_expectation)
        .collect();
        assert_eq!(report["toss"]["sources"], json!(toss), "{}", outcome.stdout);
        if report["feeds"]["state"] == "ran" {
            let feeds: Vec<Value> = section(&outcome.stdout, "공시·뉴스·거시 수집 결과", "노션 DB")
                .into_iter()
                .filter(|line| !line.starts_with("수집 상태: "))
                .map(source_expectation)
                .collect();
            assert_ne!(feeds.len(), 0, "{}", outcome.stdout);
            assert_eq!(
                report["feeds"]["sources"],
                json!(feeds),
                "{}",
                outcome.stdout
            );
        }
        let loaded: Vec<&str> = section(&outcome.stdout, "노션 적재 결과", "__end__");
        let tables: Vec<Value> = loaded
            .iter()
            .filter(|line| line.contains(": 추가 ") && !line.starts_with("  합계: "))
            .map(|line| table_expectation(line))
            .collect();
        match report["notion"]["load"].as_object() {
            Some(load) => {
                assert_eq!(load["tables"], json!(tables), "{}", outcome.stdout);
                let total = loaded
                    .iter()
                    .find(|line| line.starts_with("  합계: "))
                    .map_or(Value::Null, |line| table_expectation(line));
                assert_eq!(load["total"], total, "{}", outcome.stdout);
            }
            None => assert_eq!(tables.len(), 0, "{}", outcome.stdout),
        }
        let dashboard = loaded
            .iter()
            .find_map(|line| line.strip_prefix("  대시보드: "))
            .map(|line| format!("대시보드: {line}"));
        assert_eq!(
            report["notion"]["dashboard"]["line"]
                .as_str()
                .map(str::to_owned),
            dashboard,
            "{}",
            outcome.stdout
        );
        let reasons: Vec<&str> = outcome.stderr.lines().collect();
        assert_eq!(report["failure_reasons"], json!(reasons));
        assert_eq!(report["exit"]["code"], json!(outcome.exit.status().as_u8()));
    }

    #[test]
    fn sync_and_report_parse_their_report_paths() {
        match parse_args(&words(&[
            "sync",
            "--target",
            "test",
            "--report",
            "/r/a.json",
        ])) {
            Ok(Command::Sync(options)) => {
                assert_eq!(options.report, Some(PathBuf::from("/r/a.json")));
            }
            other => panic!("{other:?}"),
        }
        match parse_args(&words(&["sync", "--target", "test"])) {
            Ok(Command::Sync(options)) => assert_eq!(options.report, None),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            parse_args(&words(&["report"])),
            Ok(Command::Report(ReportOptions { report: None }))
        );
        assert_eq!(
            parse_args(&words(&["report", "--report=/r/b.json"])),
            Ok(Command::Report(ReportOptions {
                report: Some(PathBuf::from("/r/b.json"))
            }))
        );
        assert_eq!(
            parse_args(&words(&["report", "--help"])),
            Ok(Command::Usage)
        );
        for (list, expected) in [
            (
                &["report", "--report", "/a", "--report", "/b"][..],
                CliError::DuplicateOption,
            ),
            (&["report", "extra"], CliError::UnexpectedArgument),
            (&["report", "--target", "test"], CliError::UnknownOption),
            (&["report", "--report"], CliError::MissingValue),
            (
                &[
                    "sync", "--target", "test", "--report", "/a", "--report", "/b",
                ],
                CliError::DuplicateOption,
            ),
        ] {
            assert_eq!(parse_args(&words(list)), Err(expected), "{list:?}");
        }
    }

    #[test]
    fn a_clean_sync_report_matches_every_stdout_count() {
        let setup = Setup::new("clean", News::Clean);
        let outcome = setup.sync();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stderr);
        assert_eq!(outcome.stderr, "");
        let report = report_of(&setup);
        assert_eq!(report["version"], json!(1_u8));
        assert_eq!(report["target"], json!("test"));
        assert_eq!(
            report["exit"],
            json!({"code": 0_u8, "name": "Success", "meaning": "성공했습니다."})
        );
        assert_eq!(report["toss"]["exit"]["name"], json!("Success"));
        assert_eq!(report["feeds"]["state"], json!("ran"));
        assert_eq!(report["notion"]["state"], json!("ran"));
        assert_eq!(
            report["notion"]["prepare"]["tables"],
            json!({"created": 8_u8, "existing": 0_u8, "renamed": 0_u8, "added": 0_u8})
        );
        assert_eq!(report["notion"]["dashboard"]["block"], json!("refreshed"));
        assert_eq!(report["account_check"], json!("checked"));
        assert_eq!(report["redacted"], json!(0_u8));
        assert_eq!(
            report["toss"]["sources"].as_array().map(Vec::len),
            Some(6_usize)
        );
        let started = report["started_at"].as_str().expect("started");
        assert!(started.ends_with("+09:00"), "{started}");
        assert!(report["finished_at"].as_str().expect("finished") >= started);
        assert_matches_stdout(&report, &outcome);
        let second = setup.sync();
        let again = report_of(&setup);
        assert_matches_stdout(&again, &second);
        assert_eq!(again["notion"]["load"]["total"]["added"], json!(0_u8));
        setup.assert_nothing_leaked(&second);
    }

    #[test]
    fn a_partly_failed_sync_report_names_the_failed_sources() {
        let setup = Setup::new("partly", News::Clean);
        setup.sources.route(
            "GET",
            "/feed/finance",
            None,
            vec![FakeTossReply::status(503, &json!({"error": "down"}))],
        );
        setup.toss.route(
            "GET",
            "/api/v1/holdings",
            None,
            vec![FakeTossReply::status(503, &json!({"error": "down"}))],
        );
        let outcome = setup.sync();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        let report = report_of(&setup);
        assert_eq!(report["exit"]["code"], json!(9_u8));
        assert_eq!(report["exit"]["name"], json!("LoadPartiallyFailed"));
        assert_matches_stdout(&report, &outcome);
        let failed = |stage: &str, name: &str| {
            report[stage]["sources"]
                .as_array()
                .expect("sources")
                .iter()
                .find(|source| source["source"] == name)
                .map(|source| source["failures"].clone())
        };
        for (stage, name) in [("toss", "보유 종목"), ("feeds", "Hankyung")] {
            let found = failed(stage, name).expect("source");
            assert_ne!(found.as_array().map(Vec::len), Some(0), "{stage} {name}");
        }
        setup.assert_nothing_leaked(&outcome);
    }

    #[test]
    fn a_failed_toss_stage_report_shows_skipped_feeds_and_notion() {
        let setup = Setup::new("toss-failed", News::MentionsAccount);
        setup.toss.route(
            "GET",
            "/api/v1/accounts",
            None,
            vec![FakeTossReply::status(
                500,
                &json!({"error": {"code": "internal", "message": ACCOUNT_SEPARATED}}),
            )],
        );
        let outcome = setup.sync();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        let report = report_of(&setup);
        assert_matches_stdout(&report, &outcome);
        assert_eq!(report["toss"]["exit"]["name"], json!("TossFailed"));
        assert_eq!(report["feeds"]["state"], json!("skipped_account_check"));
        assert_eq!(report["feeds"]["sources"], json!([]));
        assert_eq!(report["notion"]["state"], json!("skipped_account_check"));
        assert_eq!(report["notion"]["load"], Value::Null);
        assert_eq!(report["account_check"], json!("unavailable"));
        for source in report["toss"]["sources"].as_array().expect("sources") {
            assert_eq!(source["failures"], json!(["서버 오류"]), "{source}");
        }
        assert_eq!(setup.notion.requests().len(), 0);
        assert!(report_path(&setup).exists());
        setup.assert_no_needles(&outcome);
    }

    #[test]
    fn an_unconfirmed_app_stop_is_reported_as_the_toss_lock_code() {
        let setup = Setup::new("lock", News::Clean);
        let outcome = setup.sync_with(FULL_ENV, &[]);
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        let report = report_of(&setup);
        assert_eq!(report["toss"]["exit"]["code"], json!(12_u8));
        assert_eq!(report["toss"]["exit"]["name"], json!("TossLockUnavailable"));
        assert_eq!(report["toss"]["sources"], json!([]));
        assert_matches_stdout(&report, &outcome);
        assert_eq!(setup.toss.requests().len(), 0);
    }

    #[test]
    fn a_failed_notion_stage_report_keeps_the_collection_counts() {
        let setup = Setup::new("notion-failed", News::Clean);
        std::fs::write(
            setup.home().join(".config/stock-collect/config.toml"),
            format!(
                "[notion]\ndata_page = \"{DATA_PAGE}\"\ntest_page = \"cccccccccccccccccccccccccccc0003\"\n"
            ),
        )
        .expect("config");
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stderr
        );
        let report = report_of(&setup);
        assert_matches_stdout(&report, &outcome);
        assert_eq!(report["notion"]["state"], json!("ran"));
        assert_eq!(report["notion"]["prepare"]["exit"]["code"], json!(8_u8));
        assert_eq!(report["notion"]["prepare"]["tables"], Value::Null);
        assert_eq!(report["notion"]["load"], Value::Null);
        assert_eq!(report["notion"]["dashboard"], Value::Null);
        assert_eq!(report["toss"]["exit"]["name"], json!("Success"));
        assert_ne!(report["failure_reasons"].as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn account_numbers_never_reach_the_report_file() {
        let setup = Setup::new("leak", News::MentionsAccount);
        let outcome = setup.sync();
        assert!(report_path(&setup).exists());
        let text = std::fs::read_to_string(report_path(&setup)).expect("report");
        for needle in LEAKS.iter().chain(ACCOUNT_SPELLINGS.iter()) {
            assert!(!text.contains(needle), "{needle} in report");
        }
        for word in ["72000", "720000", "5000000", DATA_PAGE, TEST_PAGE] {
            assert!(!text.contains(word), "{word} in report");
        }
        setup.assert_nothing_leaked(&outcome);
    }

    #[test]
    fn a_report_that_cannot_be_written_keeps_the_exit_and_says_so_once() {
        let setup = Setup::new("unwritable", News::Clean);
        let folder = setup.scratch.0.join("taken");
        let target = folder.join("last.json");
        std::fs::create_dir_all(&target).expect("directory in the way");
        let target_text = target.to_str().expect("utf8").to_owned();
        let outcome = setup.sync_with(FULL_ENV, &["--app-stopped", "--report", &target_text]);
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stderr);
        let lines: Vec<&str> = outcome.stderr.lines().collect();
        assert_eq!(lines.len(), 1, "{}", outcome.stderr);
        assert!(
            lines[0].starts_with(WRITE_FAILED_NOTICE),
            "{}",
            outcome.stderr
        );
        let left: Vec<String> = std::fs::read_dir(&folder)
            .expect("folder")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(left, vec!["last.json".to_owned()]);
        assert!(target.is_dir());

        let blocked = setup.scratch.0.join("plain-file");
        std::fs::write(&blocked, "x").expect("file");
        let below = blocked.join("last.json");
        let nested = setup.sync_with(
            FULL_ENV,
            &["--app-stopped", "--report", below.to_str().expect("utf8")],
        );
        assert_eq!(nested.exit, CollectExit::Success);
        assert_eq!(nested.stderr.lines().count(), 1, "{}", nested.stderr);
    }

    #[test]
    fn a_written_report_leaves_no_temporary_file_and_replaces_the_last_one() {
        let setup = Setup::new("atomic", News::Clean);
        let folder = report_path(&setup).parent().expect("parent").to_path_buf();
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::write(report_path(&setup), "old").expect("old report");
        assert_eq!(setup.sync().exit, CollectExit::Success);
        let names: Vec<String> = std::fs::read_dir(&folder)
            .expect("folder")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| name.contains("last_sync"))
            .collect();
        assert_eq!(names, vec!["last_sync.json".to_owned()]);
        assert_eq!(report_of(&setup)["version"], json!(1_u8));
    }

    #[test]
    fn a_run_stopped_before_start_keeps_the_previous_report() {
        let setup = Setup::new("stale", News::Clean);
        let chosen = setup.scratch.0.join("chosen.json");
        let chosen_text = chosen.to_str().expect("utf8").to_owned();
        std::fs::write(&chosen, "{\"stale\": true}").expect("stale");
        let outcome = setup.sync_with(
            Env {
                toss: None,
                notion: Some(NOTION_TOKEN),
            },
            &["--app-stopped", "--report", &chosen_text],
        );
        assert_eq!(outcome.exit, CollectExit::TossKeysMissing);
        assert_eq!(
            std::fs::read_to_string(&chosen).expect("kept"),
            "{\"stale\": true}"
        );
        assert!(!report_path(&setup).exists());
    }

    #[test]
    fn a_previous_report_that_cannot_be_removed_or_replaced_is_announced_once() {
        use std::os::unix::fs::PermissionsExt;
        let setup = Setup::new("locked", News::Clean);
        let folder = setup.scratch.0.join("locked-state");
        std::fs::create_dir_all(&folder).expect("folder");
        let previous = folder.join("last_sync.json");
        std::fs::write(&previous, "PREVIOUS-RUN").expect("previous");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555))
            .expect("read only");
        let previous_text = previous.to_str().expect("utf8").to_owned();
        let outcome = setup.sync_with(FULL_ENV, &["--app-stopped", "--report", &previous_text]);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755))
            .expect("writable again");
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stderr);
        let lines: Vec<&str> = outcome.stderr.lines().collect();
        assert_eq!(lines.len(), 1, "{}", outcome.stderr);
        assert!(
            lines[0].starts_with(WRITE_FAILED_NOTICE),
            "{}",
            outcome.stderr
        );
        assert_eq!(
            std::fs::read_to_string(&previous).expect("left"),
            "PREVIOUS-RUN"
        );
    }

    #[test]
    fn report_shows_the_last_run_without_env_or_network() {
        let setup = Setup::new("show", News::Clean);
        let missing = show(&setup, &[]);
        assert_eq!(missing.exit, CollectExit::ReportMissing);
        assert_eq!(missing.exit.status().as_u8(), 15);
        assert_eq!(missing.stdout, "");
        assert_eq!(missing.stderr.lines().count(), 1, "{}", missing.stderr);
        let synced = setup.sync();
        let before = (
            setup.toss.requests().len(),
            setup.sources.requests().len(),
            setup.notion.requests().len(),
        );
        let shown = show(&setup, &[]);
        assert_eq!(shown.exit, CollectExit::Success, "{}", shown.stderr);
        assert_eq!(shown.stderr, "");
        let printed: Value = serde_json::from_str(&shown.stdout).expect("json");
        assert_eq!(printed, report_of(&setup));
        assert_matches_stdout(&printed, &synced);
        assert_eq!(
            (
                setup.toss.requests().len(),
                setup.sources.requests().len(),
                setup.notion.requests().len(),
            ),
            before
        );
        let elsewhere = setup.scratch.0.join("copy.json");
        std::fs::copy(report_path(&setup), &elsewhere).expect("copy");
        let chosen = show(&setup, &["--report", elsewhere.to_str().expect("utf8")]);
        assert_eq!(chosen.exit, CollectExit::Success);
        assert_eq!(chosen.stdout, shown.stdout);
    }

    #[test]
    fn report_refuses_broken_or_foreign_files() {
        let setup = Setup::new("broken", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);
        let good = report_of(&setup);
        let path = setup.scratch.0.join("edited.json");
        let path_text = path.to_str().expect("utf8").to_owned();
        let mut newer = good.clone();
        newer["version"] = json!(2_u8);
        let mut extra = good.clone();
        extra["amount"] = json!("720000");
        let mut missing = good;
        missing.as_object_mut().expect("object").remove("toss");
        for body in [
            String::from("{not json"),
            String::new(),
            newer.to_string(),
            extra.to_string(),
            missing.to_string(),
        ] {
            std::fs::write(&path, &body).expect("edited");
            let outcome = show(&setup, &["--report", &path_text]);
            assert_eq!(outcome.exit, CollectExit::InputInvalid, "{body}");
            assert_eq!(outcome.stdout, "", "{body}");
            assert_eq!(outcome.stderr.lines().count(), 1, "{body}");
        }
        let folder = setup.scratch.0.join("a-folder");
        std::fs::create_dir_all(&folder).expect("folder");
        let unreadable = show(&setup, &["--report", folder.to_str().expect("utf8")]);
        assert_eq!(unreadable.exit, CollectExit::InputInvalid);
    }

    #[test]
    fn report_without_a_home_asks_for_a_path() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let exit = stock_collect::run(&words(&["report"]), &NoEnv, &mut stdout, &mut stderr);
        assert_eq!(exit, CollectExit::RuntimeUnavailable);
        assert_eq!(stdout.len(), 0);
        assert_eq!(String::from_utf8(stderr).expect("utf8").lines().count(), 1);
    }
}
