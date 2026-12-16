#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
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
    use notion_sink::column_schema;
    use notion_sink::{
        KEY_PROPERTY, LEGACY_TRADE_TIME_PROPERTY, NotionEndpoint, PaceClock, TRADE_TIME_PROPERTY,
        column_names,
    };
    use serde_json::{Map, Value, json};
    use sources::{SourceEndpoint, SourceWait};
    use stock_collect::cli::{CliArgument, CliError, Command, NotionLoadFromOptions, parse_args};
    use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
    use stock_collect::exit::CollectExit;
    use stock_collect::feeds::FeedsRuntime;
    use stock_collect::notion::{ClockUnavailable, CollectPlatform, NotionRuntime, WallClock};
    use stock_collect::toss::TossRuntime;
    use stock_collect::toss_lock::default_lock_path;
    use testkit::{FakeNotion, FakeToss, FakeTossReply, FakeTrash};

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
    const LOADED_TABLES: [&str; 6] = [
        "현재 보유",
        "보유 스냅샷",
        "거래 내역",
        "일별 시세",
        "공시",
        "뉴스",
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
                "stock-collect-sync-{name}-{}-{}",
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

        fn active(&self, title: &str) -> Vec<String> {
            let mut keys: Vec<String> = self
                .notion
                .active_rows(TEST_PAGE, title)
                .into_iter()
                .map(|row| row.key)
                .collect();
            keys.sort();
            keys
        }

        fn row_counts(&self) -> BTreeMap<&'static str, usize> {
            LOADED_TABLES
                .iter()
                .map(|title| (*title, self.notion.active_rows(TEST_PAGE, title).len()))
                .collect()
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

    fn line_of<'text>(stdout: &'text str, label: &str) -> &'text str {
        stdout
            .lines()
            .find(|line| line.starts_with(&format!("{label}: ")))
            .unwrap_or_else(|| panic!("{label} line missing in {stdout}"))
    }

    fn words(list: &[&str]) -> Vec<CliArgument> {
        list.iter()
            .map(|word| CliArgument::new(OsString::from(*word)))
            .collect()
    }

    #[test]
    fn load_from_parses_its_folder_and_refuses_a_second_input() {
        assert_eq!(
            parse_args(&words(&[
                "notion-load",
                "--target",
                "test",
                "--from",
                "/x/toss"
            ])),
            Ok(Command::NotionLoadFrom(NotionLoadFromOptions {
                target: application::SinkTarget::Test,
                config: None,
                folder: PathBuf::from("/x/toss"),
            }))
        );
        assert_eq!(
            parse_args(&words(&[
                "notion-load",
                "--target",
                "test",
                "--from",
                "/x",
                "--input",
                "a.jsonl"
            ])),
            Err(CliError::ConflictingInput)
        );
        assert_eq!(
            parse_args(&words(&["notion-init", "--target", "test", "--from", "/x"])),
            Err(CliError::UnknownOption)
        );
    }

    #[test]
    fn sync_parses_its_options() {
        match parse_args(&words(&[
            "sync",
            "--target=data",
            "--toss-dir",
            "/a",
            "--feeds-dir=/b",
            "--app-stopped",
        ])) {
            Ok(Command::Sync(options)) => {
                assert_eq!(options.target, application::SinkTarget::Data);
                assert_eq!(options.toss_dir, Some(PathBuf::from("/a")));
                assert_eq!(options.feeds_dir, Some(PathBuf::from("/b")));
                assert_eq!(
                    options.app_stopped,
                    stock_collect::toss_lock::AppStopConfirmation::Confirmed
                );
            }
            other => panic!("{other:?}"),
        }
        for (list, expected) in [
            (&["sync"][..], CliError::MissingTarget),
            (&["sync", "--target", "prod"], CliError::InvalidTarget),
            (
                &["sync", "--target", "test", "--out-dir", "/a"],
                CliError::UnknownOption,
            ),
            (
                &["sync", "--target", "test", "--app-stopped", "--app-stopped"],
                CliError::DuplicateOption,
            ),
            (
                &["sync", "--target", "test", "extra"],
                CliError::UnexpectedArgument,
            ),
            (
                &["sync", "--target", "test", "--toss-key", "x"],
                CliError::ForbiddenSecretOption,
            ),
        ] {
            assert_eq!(parse_args(&words(list)), Err(expected), "{list:?}");
        }
        assert_eq!(parse_args(&words(&["sync", "--help"])), Ok(Command::Usage));
    }

    #[test]
    fn sync_never_sends_or_writes_the_account_number_tokens_or_keys() {
        let setup = Setup::new("leak", News::MentionsAccount);
        let first = setup.sync();
        assert_eq!(
            first.exit,
            CollectExit::LoadPartiallyFailed,
            "{}\n{}",
            first.stdout,
            first.stderr
        );
        assert!(
            line_of(&first.stdout, "Hankyung").contains("실패 계좌번호 일치"),
            "{}",
            first.stdout
        );
        assert!(
            line_of(&first.stdout, "Hankyung").contains("건너뜀 7"),
            "{}",
            first.stdout
        );
        assert!(first.stdout.contains("노션 적재 결과"), "{}", first.stdout);
        let news = setup.active("뉴스");
        assert_eq!(news.len(), 12, "{news:?}");
        assert!(
            !std::fs::read_to_string(setup.feeds_dir().join("news.jsonl"))
                .expect("news")
                .contains("관련 기사")
        );
        setup.assert_nothing_leaked(&first);

        let counts = setup.row_counts();
        let second = setup.sync();
        assert_eq!(
            second.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            second.stderr
        );
        assert_eq!(setup.row_counts(), counts);
        setup.assert_nothing_leaked(&second);
        for title in LOADED_TABLES {
            assert!(counts[title] > 0, "{title} empty: {counts:?}");
        }
    }

    #[test]
    fn clean_sync_exits_zero_and_a_second_run_adds_no_rows() {
        let setup = Setup::new("clean", News::Clean);
        let first = setup.sync();
        assert_eq!(
            first.exit,
            CollectExit::Success,
            "{}\n{}",
            first.stdout,
            first.stderr
        );
        assert_eq!(first.stderr, "");
        for heading in [
            "토스 수집 결과",
            "공시·뉴스·거시 수집 결과",
            "노션 DB: 새로 만든 것 8개, 있던 것 0개",
            "노션 적재 결과",
        ] {
            assert!(
                first.stdout.contains(heading),
                "{heading}: {}",
                first.stdout
            );
        }
        assert_eq!(
            setup.active("현재 보유"),
            vec!["계좌 1|KR|000660", "계좌 1|KR|005930"]
        );
        let disclosures = setup.notion.active_rows(TEST_PAGE, "공시");
        let dart = disclosures
            .iter()
            .find(|row| row.key.ends_with("20261209800749"))
            .expect("dart row");
        assert_eq!(dart.properties["공시 시각"]["date"]["start"], "2026-12-09");
        let trades = setup.notion.active_rows(TEST_PAGE, "거래 내역");
        assert_eq!(trades.len(), 3);
        assert!(trades[0].properties.get(TRADE_TIME_PROPERTY).is_some());
        assert!(
            trades[0]
                .properties
                .get(LEGACY_TRADE_TIME_PROPERTY)
                .is_none()
        );

        let counts = setup.row_counts();
        let second = setup.sync();
        assert_eq!(second.exit, CollectExit::Success, "{}", second.stderr);
        assert_eq!(setup.row_counts(), counts);
        assert!(
            line_of(&second.stdout, "  합계").starts_with("  합계: 추가 0, 갱신"),
            "{}",
            second.stdout
        );
        setup.assert_nothing_leaked(&second);
    }

    #[test]
    fn selling_a_holding_archives_it_from_current_holdings_in_notion() {
        let setup = Setup::new("sold", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);
        assert_eq!(
            setup.active("현재 보유"),
            vec!["계좌 1|KR|000660", "계좌 1|KR|005930"]
        );
        setup.toss.route(
            "GET",
            "/api/v1/holdings",
            None,
            ok(&holdings(&[holding_item("005930", "삼성전자", "10")])),
        );
        let sold = setup.sync();
        assert_eq!(sold.exit, CollectExit::Success, "{}", sold.stderr);
        assert_eq!(setup.active("현재 보유"), vec!["계좌 1|KR|005930"]);
        let archived: Vec<String> = setup
            .notion
            .rows(TEST_PAGE, "현재 보유")
            .into_iter()
            .filter(|row| row.trashed == FakeTrash::Trashed)
            .map(|row| row.key)
            .collect();
        assert_eq!(archived, vec!["계좌 1|KR|000660"]);
        setup.assert_nothing_leaked(&sold);
    }

    #[test]
    fn toss_names_showing_the_account_tail_are_held_back_as_account_matches() {
        let setup = Setup::new("tail", News::Clean);
        setup.toss.route(
            "GET",
            "/api/v1/holdings",
            None,
            ok(&holdings(&[
                holding_item("005930", "삼성전자", "10"),
                holding_item("000660", "메모 끝 437731", "10"),
            ])),
        );
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stderr
        );
        assert!(
            line_of(&outcome.stdout, "보유 종목").contains("계좌번호 일치"),
            "{}",
            outcome.stdout
        );
        assert_eq!(setup.active("현재 보유").len(), 0);
        setup.assert_nothing_leaked(&outcome);
    }

    #[test]
    fn cancelled_trades_leave_evidence_and_are_archived_in_notion_once() {
        let setup = Setup::new("cancel", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);
        assert_eq!(setup.active("거래 내역").len(), 3);
        let mut rows = trade_rows();
        rows[0]["isCancellation"] = json!(true);
        setup.toss.route(
            "GET",
            "/api/v1/transactions",
            None,
            ok(&transactions(&rows)),
        );
        let cancelled = setup.sync();
        assert_eq!(cancelled.exit, CollectExit::Success, "{}", cancelled.stderr);
        assert!(
            line_of(&cancelled.stdout, "거래 내역").contains("취소 반영 1"),
            "{}",
            cancelled.stdout
        );
        let evidence =
            std::fs::read_to_string(setup.toss_dir().join("transaction_cancelled.jsonl"))
                .expect("evidence");
        assert_eq!(evidence.lines().count(), 1);
        let line: Value = serde_json::from_str(evidence.trim()).expect("json");
        assert_eq!(line["kind"], "transaction_cancel");
        assert_eq!(line["account"], "계좌 1");
        assert_eq!(setup.active("거래 내역").len(), 2);
        let trashed = |seen: &Setup| {
            seen.notion
                .rows(TEST_PAGE, "거래 내역")
                .iter()
                .filter(|row| row.trashed == FakeTrash::Trashed)
                .count()
        };
        assert_eq!(trashed(&setup), 1);

        let again = setup.sync();
        assert_eq!(again.exit, CollectExit::Success, "{}", again.stderr);
        assert_eq!(setup.active("거래 내역").len(), 2);
        assert_eq!(trashed(&setup), 1);
        assert_eq!(
            std::fs::read_to_string(setup.toss_dir().join("transaction_cancelled.jsonl"))
                .expect("evidence")
                .lines()
                .count(),
            1
        );
    }

    #[test]
    fn trade_lines_written_under_the_old_time_key_stay_the_same_trades() {
        let setup = Setup::new("legacy", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);
        let trades = setup.toss_dir().join("transaction.jsonl");
        let fresh = std::fs::read_to_string(&trades).expect("trades");
        assert_eq!(fresh.matches("\"processed_at\"").count(), 3, "{fresh}");
        assert_eq!(fresh.matches("\"executed_at\"").count(), 0, "{fresh}");
        let legacy = fresh.replace("\"processed_at\"", "\"executed_at\"");
        std::fs::write(&trades, &legacy).expect("legacy");

        let rerun = setup.sync();
        assert_eq!(rerun.exit, CollectExit::Success, "{}", rerun.stderr);
        let rerun_line = line_of(&rerun.stdout, "거래 내역");
        assert!(rerun_line.contains("새 항목 0"), "{}", rerun.stdout);
        assert!(!rerun_line.contains("손상 복구"), "{}", rerun.stdout);
        assert_eq!(std::fs::read_to_string(&trades).expect("trades"), legacy);
        assert_eq!(setup.active("거래 내역").len(), 3);
        assert_eq!(setup.notion.rows(TEST_PAGE, "거래 내역").len(), 3);

        let mut rows = trade_rows();
        rows[0]["isCancellation"] = json!(true);
        setup.toss.route(
            "GET",
            "/api/v1/transactions",
            None,
            ok(&transactions(&rows)),
        );
        let cancelled = setup.sync();
        assert_eq!(cancelled.exit, CollectExit::Success, "{}", cancelled.stderr);
        let cancelled_line = line_of(&cancelled.stdout, "거래 내역");
        assert!(cancelled_line.contains("새 항목 0"), "{}", cancelled.stdout);
        assert!(
            cancelled_line.contains("취소 반영 1"),
            "{}",
            cancelled.stdout
        );
        assert!(
            !cancelled_line.contains("손상 복구"),
            "{}",
            cancelled.stdout
        );
        let kept = std::fs::read_to_string(&trades).expect("trades");
        assert_eq!(kept.lines().count(), 2, "{kept}");
        assert_eq!(kept.matches("\"executed_at\"").count(), 2, "{kept}");
        assert_eq!(kept.matches("\"processed_at\"").count(), 0, "{kept}");
        assert_eq!(setup.active("거래 내역").len(), 2);
        assert_eq!(setup.notion.rows(TEST_PAGE, "거래 내역").len(), 3);
    }

    fn assert_unchecked_run(setup: &Setup, outcome: &Outcome) {
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stderr
        );
        assert!(
            outcome
                .stdout
                .contains("공시·뉴스·거시: 계좌번호 검사 불가로 건너뜀"),
            "{}",
            outcome.stdout
        );
        assert!(
            outcome.stderr.contains("노션에 아무것도 보내지 않았습니다"),
            "{}",
            outcome.stderr
        );
        assert_eq!(setup.sources.requests().len(), 0);
        assert_eq!(setup.notion.requests().len(), 0);
        assert!(!setup.feeds_dir().join("news.jsonl").exists());
        assert!(!setup.toss_dir().join("current_holdings.jsonl").exists());
        setup.assert_no_needles(outcome);
    }

    #[test]
    fn unknown_account_numbers_skip_feeds_and_send_nothing_to_notion() {
        let setup = Setup::new("unguarded", News::MentionsAccount);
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
        assert!(
            line_of(&outcome.stdout, "보유 종목").contains("실패 서버 오류"),
            "{}",
            outcome.stdout
        );
        assert_unchecked_run(&setup, &outcome);
    }

    #[test]
    fn masked_or_empty_account_lists_skip_feeds_and_send_nothing_to_notion() {
        for (name, accounts) in [
            (
                "masked",
                json!([{"accountNo": "987-65-43**31", "accountSeq": 413_i64, "accountType": "BROKERAGE"}]),
            ),
            (
                "lettered",
                json!([{"accountNo": "acct 98765437731 ref 12", "accountSeq": 413_i64, "accountType": "BROKERAGE"}]),
            ),
            ("empty", json!([])),
        ] {
            let setup = Setup::new(name, News::MentionsAccount);
            setup.toss.route(
                "GET",
                "/api/v1/accounts",
                None,
                ok(&json!({ "result": accounts })),
            );
            setup.toss.route(
                "GET",
                "/api/v1/holdings",
                None,
                ok(&holdings(&[holding_item("000660", "메모 끝 437731", "10")])),
            );
            let outcome = setup.sync();
            assert!(
                line_of(&outcome.stdout, "보유 종목").contains("실패 응답 형식"),
                "{name}: {}",
                outcome.stdout
            );
            assert_unchecked_run(&setup, &outcome);
        }
    }

    #[test]
    fn a_failed_stage_keeps_later_stages_and_previous_notion_rows() {
        let setup = Setup::new("stages", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);
        let counts = setup.row_counts();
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
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stdout
        );
        for label in ["보유 종목", "Hankyung"] {
            let line = line_of(&outcome.stdout, label);
            assert!(
                line.contains(", 실패 ") && !line.contains("실패 없음"),
                "{line}"
            );
        }
        assert!(
            outcome.stdout.contains("노션 적재 결과"),
            "{}",
            outcome.stdout
        );
        assert_eq!(setup.row_counts(), counts);
        setup.assert_nothing_leaked(&outcome);
    }

    #[test]
    fn missing_keys_or_token_stop_sync_before_any_request() {
        let setup = Setup::new("keys", News::Clean);
        let no_toss = setup.sync_with(
            Env {
                toss: None,
                notion: Some(NOTION_TOKEN),
            },
            &["--app-stopped"],
        );
        assert_eq!(no_toss.exit, CollectExit::TossKeysMissing);
        assert_eq!(no_toss.exit.status().as_u8(), 5);
        let no_notion = setup.sync_with(
            Env {
                toss: Some((CLIENT_ID, CLIENT_SECRET)),
                notion: None,
            },
            &["--app-stopped"],
        );
        assert_eq!(no_notion.exit, CollectExit::NotionTokenMissing);
        std::fs::write(
            setup.home().join(".config/stock-collect/config.toml"),
            "[notion]\n",
        )
        .expect("broken config");
        let bad_config = setup.sync();
        assert_eq!(bad_config.exit, CollectExit::ConfigInvalid);
        for outcome in [&no_toss, &no_notion, &bad_config] {
            assert_eq!(outcome.stdout, "");
            assert_ne!(outcome.stderr, "");
        }
        assert_eq!(setup.toss.requests().len(), 0);
        assert_eq!(setup.sources.requests().len(), 0);
        assert_eq!(setup.notion.requests().len(), 0);
    }

    #[test]
    fn busy_token_lock_skips_every_later_stage() {
        let setup = Setup::new("busy", News::MentionsAccount);
        let outcome = setup.sync_with(FULL_ENV, &[]);
        assert_eq!(setup.toss.requests().len(), 0);
        assert_unchecked_run(&setup, &outcome);
    }

    #[test]
    fn output_folders_inside_a_repository_are_refused() {
        let setup = Setup::new("inside", News::Clean);
        std::fs::create_dir_all(setup.scratch.0.join("repo/.git")).expect("git marker");
        let inside = setup.scratch.0.join("repo/out");
        let inside_text = inside.to_str().expect("utf8");
        let outcome = setup.run_words(
            FULL_ENV,
            &[
                "sync",
                "--target",
                "test",
                "--toss-dir",
                inside_text,
                "--feeds-dir",
                inside_text,
                "--app-stopped",
            ],
        );
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert!(!inside.exists());
        assert_eq!(setup.toss.requests().len(), 0);
        assert_eq!(setup.sources.requests().len(), 0);
        assert_eq!(setup.notion.requests().len(), 0);
    }

    fn run_on(platform: &Platform, words: &[&str]) -> (CollectExit, String) {
        let arguments: Vec<CliArgument> = words
            .iter()
            .map(|word| CliArgument::new(OsString::from(*word)))
            .collect();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let exit =
            stock_collect::run_with(&arguments, (&FULL_ENV, platform), &mut stdout, &mut stderr);
        (exit, String::from_utf8(stdout).expect("stdout"))
    }

    fn load_from(platform: &Platform, folder: &std::path::Path) -> (CollectExit, String) {
        let path = folder.to_str().expect("utf8");
        run_on(
            platform,
            &["notion-load", "--target", "test", "--from", path],
        )
    }

    #[test]
    fn load_from_reads_toss_and_feeds_output_folders_as_they_are() {
        let setup = Setup::new("from", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);
        let fresh = FakeNotion::start(NOTION_TOKEN, &[DATA_PAGE, TEST_PAGE]).expect("notion");
        let platform = Platform {
            notion_port: fresh.port(),
            ..setup.platform()
        };
        let (init, _shown) = run_on(&platform, &["notion-init", "--target", "test"]);
        assert_eq!(init, CollectExit::Success);
        let (toss_exit, toss_out) = load_from(&platform, &setup.toss_dir());
        assert_eq!(toss_exit, CollectExit::Success, "{toss_out}");
        let (feeds_exit, feeds_out) = load_from(&platform, &setup.feeds_dir());
        assert_eq!(feeds_exit, CollectExit::Success, "{feeds_out}");
        for title in LOADED_TABLES {
            assert_eq!(
                fresh.active_rows(TEST_PAGE, title).len(),
                setup.notion.active_rows(TEST_PAGE, title).len(),
                "{title}"
            );
        }
        let (again, again_out) = load_from(&platform, &setup.toss_dir());
        assert_eq!(again, CollectExit::Success);
        assert!(again_out.contains("합계: 추가 0"), "{again_out}");
    }

    #[test]
    fn load_from_reports_empty_folders_and_unreadable_lines() {
        let setup = Setup::new("from-bad", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);
        let platform = setup.platform();
        let empty = setup.scratch.0.join("empty");
        std::fs::create_dir_all(&empty).expect("empty");
        assert_eq!(load_from(&platform, &empty).0, CollectExit::InputInvalid);

        let broken = setup.scratch.0.join("broken");
        std::fs::create_dir_all(&broken).expect("broken");
        std::fs::copy(
            setup.feeds_dir().join("news.jsonl"),
            broken.join("news.jsonl"),
        )
        .expect("copy");
        let mut text = std::fs::read_to_string(broken.join("news.jsonl")).expect("news");
        text.push_str("{\"kind\":\"news\"}\n");
        std::fs::write(broken.join("news.jsonl"), text).expect("write");
        let (partial, partial_out) = load_from(&platform, &broken);
        assert_eq!(partial, CollectExit::LoadPartiallyFailed);
        assert!(
            partial_out.contains("읽지 못한 줄: news.jsonl 1"),
            "{partial_out}"
        );
    }

    #[test]
    fn trade_lines_take_the_settlement_processing_time_under_either_name() {
        let line = |key: &str| {
            format!(
                "{{\"kind\":\"transaction\",\"execution_id\":\"exec-1\",\"{key}\":\"2026-12-15T06:10:00+09:00\",\"account\":\"계좌 1\",\"name\":\"삼성전자\",\"symbol\":\"005930\",\"market\":\"KR\",\"side\":\"buy\",\"quantity\":\"1\",\"price\":\"70000\",\"amount\":\"70000\",\"fee_tax\":null,\"currency\":null}}"
            )
        };
        for key in ["processed_at", "executed_at"] {
            match stock_collect::records::parse_line(&line(key), 1) {
                Ok(application::CollectRecord::Transaction(trade)) => {
                    assert_eq!(trade.processed_at.as_str(), "2026-12-15T06:10:00+09:00");
                }
                other => panic!("{key}: {other:?}"),
            }
        }
        let both = line("processed_at").replacen(
            "\"account\"",
            "\"executed_at\":\"2026-12-15T06:10:00+09:00\",\"account\"",
            1,
        );
        match stock_collect::records::parse_line(&both, 1) {
            Ok(record) => panic!("{record:?}"),
            Err(_error) => {}
        }
        let cancel = r#"{"kind":"transaction_cancel","account":"계좌 1","execution_id":"exec-1"}"#;
        assert!(matches_cancel(stock_collect::records::parse_line(
            cancel, 1
        )));
    }

    fn matches_cancel(
        parsed: Result<application::CollectRecord, stock_collect::records::InputError>,
    ) -> bool {
        match parsed {
            Ok(application::CollectRecord::TransactionCancel(cancel)) => {
                cancel.execution_id.as_str() == "exec-1" && cancel.account.as_str() == "계좌 1"
            }
            Ok(_) | Err(_) => false,
        }
    }

    #[test]
    fn notion_init_reports_the_renamed_legacy_column_once() {
        let setup = Setup::new("rename", News::Clean);
        let mut schema = Map::new();
        for name in column_names(application::SinkTable::Transactions) {
            let shown = if name == TRADE_TIME_PROPERTY {
                LEGACY_TRADE_TIME_PROPERTY
            } else {
                name
            };
            let kind = column_schema(application::SinkTable::Transactions, name).expect("kind");
            schema.insert(String::from(shown), kind);
        }
        setup
            .notion
            .add_database_with_schema(TEST_PAGE, "거래 내역", &Value::Object(schema));
        let first = setup.run_words(FULL_ENV, &["notion-init", "--target", "test"]);
        assert_eq!(first.exit, CollectExit::Success, "{}", first.stderr);
        assert_eq!(
            first.stdout,
            "노션 DB: 새로 만든 것 7개, 있던 것 1개\n노션 DB 열 이름 바꿈: 1개\n"
        );
        let second = setup.run_words(FULL_ENV, &["notion-init", "--target", "test"]);
        assert_eq!(second.stdout, "노션 DB: 새로 만든 것 0개, 있던 것 8개\n");
    }

    fn notion_text(setup: &Setup) -> String {
        let mut sent = String::new();
        for request in setup.notion.requests() {
            sent.push_str(&request.path);
            sent.push(' ');
            sent.push_str(&request.body);
            sent.push('\n');
        }
        sent
    }

    fn assert_notion_lacks(setup: &Setup, needles: &[&str]) {
        let sent = notion_text(setup);
        for needle in needles {
            assert!(!sent.contains(needle), "{needle} reached notion");
        }
    }

    fn leave_plain_lines(setup: &Setup) {
        let feeds = setup.feeds_dir();
        let toss = setup.toss_dir();
        let plain_feeds = setup.run_words(
            FULL_ENV,
            &["feeds", "--out-dir", feeds.to_str().expect("utf8")],
        );
        assert_eq!(
            plain_feeds.exit,
            CollectExit::Success,
            "{}",
            plain_feeds.stderr
        );
        let plain_toss = setup.run_words(
            FULL_ENV,
            &[
                "toss",
                "--out-dir",
                toss.to_str().expect("utf8"),
                "--app-stopped",
            ],
        );
        assert_eq!(
            plain_toss.exit,
            CollectExit::Success,
            "{}",
            plain_toss.stderr
        );
        let left = |path: PathBuf| std::fs::read_to_string(path).expect("left lines");
        assert!(left(feeds.join("news.jsonl")).contains("437731"));
        assert!(left(toss.join("current_holdings.jsonl")).contains("끝 37731"));
        assert_eq!(setup.notion.requests().len(), 0);
    }

    #[test]
    fn lines_left_by_plain_feeds_and_toss_runs_are_held_back_at_load() {
        let setup = Setup::new("plain-left", News::MentionsAccount);
        setup.toss.route(
            "GET",
            "/api/v1/holdings",
            None,
            ok(&holdings(&[
                holding_item("005930", "삼성전자", "10"),
                holding_item("000660", "메모 끝 37731", "10"),
            ])),
        );
        leave_plain_lines(&setup);

        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stderr
        );
        let held = outcome
            .stdout
            .lines()
            .find(|line| line.starts_with("  보내지 않음: 계좌번호 일치 "))
            .unwrap_or_else(|| panic!("no held-back line in {}", outcome.stdout));
        let count: usize = held
            .trim_start_matches("  보내지 않음: 계좌번호 일치 ")
            .parse()
            .expect("count");
        assert!(count >= ACCOUNT_SPELLINGS.len().saturating_add(2), "{held}");
        assert_ne!(setup.notion.requests().len(), 0);
        assert_ne!(setup.active("뉴스").len(), 0);
        let needles: Vec<&str> = LEAKS
            .iter()
            .chain(ACCOUNT_SPELLINGS.iter())
            .chain(std::iter::once(&"37731"))
            .copied()
            .collect();
        assert_notion_lacks(&setup, &needles);
    }

    #[test]
    fn letter_separated_account_numbers_never_reach_notion() {
        for (index, separator) in ['\u{3161}', '\u{30FC}', '\u{4E00}', '\u{318D}', 'x']
            .into_iter()
            .enumerate()
        {
            let setup = Setup::new(&format!("lettered-{index}"), News::Clean);
            let spelled = format!("98{separator}7654{separator}37{separator}731");
            setup.toss.route(
                "GET",
                "/api/v1/holdings",
                None,
                ok(&holdings(&[
                    holding_item("005930", "삼성전자", "10"),
                    holding_item("000660", &format!("메모 {spelled}"), "10"),
                ])),
            );
            let outcome = setup.sync();
            assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed, "{spelled}");
            assert!(
                line_of(&outcome.stdout, "보유 종목").contains("계좌번호 일치"),
                "{}",
                outcome.stdout
            );
            assert_notion_lacks(&setup, &[spelled.as_str()]);
        }
    }

    fn short_tail_news(setup: &Setup) {
        let path = setup.feeds_dir().join("news.jsonl");
        let text = std::fs::read_to_string(&path).expect("news");
        let first: Value = serde_json::from_str(text.lines().next().expect("line")).expect("json");
        let mut added = text;
        for (tag, title) in [
            ("tail5", "계좌 끝자리 37731 기사"),
            ("tail4", "계좌 끝자리 7731 기사"),
        ] {
            let mut line = first.clone();
            line["id"] = json!(format!("short-{tag}"));
            line["title"] = json!(title);
            line["url"] = json!(format!("https://www.hankyung.com/article/short-{tag}"));
            added.push_str(&line.to_string());
            added.push('\n');
        }
        std::fs::write(&path, added).expect("news");
    }

    #[test]
    fn short_account_tails_never_reach_notion_except_four_digits_in_news() {
        let setup = Setup::new("short-tail", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);
        short_tail_news(&setup);
        setup.toss.route(
            "GET",
            "/api/v1/holdings",
            None,
            ok(&holdings(&[
                holding_item("005930", "삼성전자", "10"),
                holding_item("000660", "메모 끝 37731", "10"),
                holding_item("035720", "메모 끝 7731", "10"),
            ])),
        );
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stderr
        );
        assert!(
            line_of(&outcome.stdout, "보유 종목").contains("계좌번호 일치"),
            "{}",
            outcome.stdout
        );
        assert!(
            outcome.stdout.contains("  보내지 않음: 계좌번호 일치 1\n"),
            "{}",
            outcome.stdout
        );
        assert_notion_lacks(&setup, &["37731", "끝 7731"]);
        assert!(notion_text(&setup).contains("계좌 끝자리 7731 기사"));
    }

    fn legacy_notion() -> FakeNotion {
        let fresh = FakeNotion::start(NOTION_TOKEN, &[DATA_PAGE, TEST_PAGE]).expect("notion");
        let mut schema = Map::new();
        for name in column_names(application::SinkTable::Transactions) {
            let (shown, kind) = match name {
                TRADE_TIME_PROPERTY => (
                    LEGACY_TRADE_TIME_PROPERTY,
                    json!({"id": "fk%5EY", "date": {}}),
                ),
                KEY_PROPERTY => (name, json!({"title": {}})),
                _ => (name, transaction_kind(name)),
            };
            schema.insert(String::from(shown), kind);
        }
        fresh.add_database_with_schema(TEST_PAGE, "거래 내역", &Value::Object(schema));
        for title in [
            "현재 보유",
            "보유 스냅샷",
            "계좌 요약",
            "일별 시세",
            "공시",
            "뉴스",
            "실행 기록",
        ] {
            fresh.add_database(TEST_PAGE, title);
        }
        fresh
    }

    fn assert_renamed_and_loaded(fresh: &FakeNotion, exit: CollectExit, out: &str, rows: usize) {
        assert_eq!(exit, CollectExit::Success, "{out}");
        let schema = fresh
            .database_schema(TEST_PAGE, "거래 내역")
            .expect("schema");
        assert!(schema.get(TRADE_TIME_PROPERTY).is_some(), "{schema}");
        assert!(schema.get(LEGACY_TRADE_TIME_PROPERTY).is_none(), "{schema}");
        assert_eq!(fresh.active_rows(TEST_PAGE, "거래 내역").len(), rows);
        assert_eq!(fresh.rows(TEST_PAGE, "현재 보유").len(), 0);
    }

    #[test]
    fn notion_load_renames_a_legacy_trade_column_before_loading() {
        let setup = Setup::new("legacy-load", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);

        let from_notion = legacy_notion();
        let from_platform = Platform {
            notion_port: from_notion.port(),
            ..setup.platform()
        };
        let trades = setup.toss_dir().join("transaction.jsonl");
        let input = setup.scratch.0.join("trades-only");
        std::fs::create_dir_all(&input).expect("folder");
        std::fs::copy(&trades, input.join("transaction.jsonl")).expect("copy");
        let (exit, out) = load_from(&from_platform, &input);
        assert_renamed_and_loaded(&from_notion, exit, &out, 3);
        let (again, again_out) = load_from(&from_platform, &input);
        assert_renamed_and_loaded(&from_notion, again, &again_out, 3);

        let input_notion = legacy_notion();
        let input_platform = Platform {
            notion_port: input_notion.port(),
            ..setup.platform()
        };
        let (input_exit, input_out) = run_on(
            &input_platform,
            &[
                "notion-load",
                "--target",
                "test",
                "--input",
                trades.to_str().expect("utf8"),
            ],
        );
        assert_renamed_and_loaded(&input_notion, input_exit, &input_out, 3);
    }

    fn route_holdings(setup: &Setup, items: &[Value]) {
        setup
            .toss
            .route("GET", "/api/v1/holdings", None, ok(&holdings(items)));
    }

    fn trade_of(symbol: &str, kind: &str, day: &str) -> Value {
        let mut row = trade(
            kind,
            ["1", "71500", "71500"],
            [day, &format!("{day}T06:10:00+09:00")],
        );
        row["symbol"] = json!(symbol);
        row["isinCode"] = json!(format!("KR7{symbol}003"));
        row
    }

    fn archived(setup: &Setup, title: &str) -> Vec<String> {
        setup
            .notion
            .rows(TEST_PAGE, title)
            .into_iter()
            .filter(|row| row.trashed == FakeTrash::Trashed)
            .map(|row| row.key)
            .collect()
    }

    fn local(setup: &Setup, file: &str) -> String {
        std::fs::read_to_string(setup.toss_dir().join(file)).expect("local file")
    }

    fn assert_clean_run(outcome: &Outcome) {
        assert_eq!(
            outcome.exit,
            CollectExit::Success,
            "{}\n{}",
            outcome.stdout,
            outcome.stderr
        );
        assert!(
            !outcome.stdout.contains("계좌번호 일치"),
            "{}",
            outcome.stdout
        );
    }

    #[test]
    fn a_held_symbol_ending_like_the_account_tail_is_loaded_and_sync_succeeds() {
        let setup = Setup::new("symbol-tail", News::Clean);
        route_holdings(
            &setup,
            &[
                holding_item("005930", "삼성전자", "10"),
                holding_item("017731", "가상종목", "10"),
            ],
        );
        let first = setup.sync();
        assert_clean_run(&first);
        let second = setup.sync();
        assert_clean_run(&second);
        assert_eq!(
            setup.active("현재 보유"),
            vec!["계좌 1|KR|005930", "계좌 1|KR|017731"]
        );
        assert!(local(&setup, "current_holdings.jsonl").contains("\"017731\""));
        setup.assert_nothing_leaked(&second);
    }

    #[test]
    fn selling_one_symbol_and_buying_one_ending_like_the_account_tail_archives_and_loads() {
        let setup = Setup::new("swap-tail", News::Clean);
        route_holdings(&setup, &[holding_item("005930", "삼성전자", "10")]);
        assert_clean_run(&setup.sync());
        route_holdings(&setup, &[holding_item("017731", "가상종목", "3")]);
        setup.toss.route(
            "GET",
            "/api/v1/transactions",
            None,
            ok(&transactions(&[
                trade_of("017731", "BUY", "2026-03-25"),
                trade_of("005930", "SELL", "2026-03-24"),
            ])),
        );
        let swapped = setup.sync();
        assert_clean_run(&swapped);
        assert_eq!(setup.active("현재 보유"), vec!["계좌 1|KR|017731"]);
        assert_eq!(archived(&setup, "현재 보유"), vec!["계좌 1|KR|005930"]);
        let holdings_file = local(&setup, "current_holdings.jsonl");
        assert!(holdings_file.contains("\"017731\""), "{holdings_file}");
        assert!(!holdings_file.contains("\"005930\""), "{holdings_file}");
        let bought = setup
            .notion
            .active_rows(TEST_PAGE, "거래 내역")
            .iter()
            .filter(|row| row.properties.to_string().contains("017731"))
            .count();
        assert_eq!(bought, 1);
        setup.assert_nothing_leaked(&swapped);
    }

    #[test]
    fn an_account_ending_like_a_listed_symbol_keeps_the_instrument_master() {
        let setup = Setup::new("instrument-tail", News::Clean);
        setup.toss.route(
            "GET",
            "/api/v1/accounts",
            None,
            ok(&json!({"result": [
                {"accountNo": "12345605930", "accountSeq": 413_i64, "accountType": "BROKERAGE"}
            ]})),
        );
        let outcome = setup.sync();
        assert_clean_run(&outcome);
        assert!(local(&setup, "instrument.jsonl").contains("\"005930\""));
        assert!(
            setup
                .active("현재 보유")
                .contains(&String::from("계좌 1|KR|005930"))
        );
        assert_notion_lacks(&setup, &["12345605930", "605930"]);
    }

    #[test]
    fn names_spelling_the_account_with_spaced_letter_separators_are_held_back() {
        let setup = Setup::new("spaced-letters", News::Clean);
        let spelled = "98 \u{3161} 7654 \u{3161} 37 \u{3161} 731";
        route_holdings(
            &setup,
            &[
                holding_item("005930", "삼성전자", "10"),
                holding_item("000660", &format!("메모 {spelled}"), "10"),
            ],
        );
        let outcome = setup.sync();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed, "{spelled}");
        assert!(
            line_of(&outcome.stdout, "보유 종목").contains("계좌번호 일치"),
            "{}",
            outcome.stdout
        );
        assert_notion_lacks(&setup, &[spelled]);
    }

    #[test]
    fn held_back_records_leave_a_partial_run_log_row_counting_them_as_failed() {
        let setup = Setup::new("runlog-held", News::MentionsAccount);
        route_holdings(
            &setup,
            &[
                holding_item("005930", "삼성전자", "10"),
                holding_item("000660", "메모 끝 37731", "10"),
            ],
        );
        leave_plain_lines(&setup);
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stderr
        );
        let held: u64 = outcome
            .stdout
            .lines()
            .find_map(|line| line.strip_prefix("  보내지 않음: 계좌번호 일치 "))
            .unwrap_or_else(|| panic!("no held-back line in {}", outcome.stdout))
            .parse()
            .expect("held count");
        assert!(held > 0);
        let logs = setup.notion.active_rows(TEST_PAGE, "실행 기록");
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].properties["결과"]["select"]["name"], "일부 실패");
        assert_eq!(logs[0].properties["실패"]["number"], json!(held));
    }

    #[test]
    fn accounts_are_listed_once_for_the_guard_and_the_collection() {
        let setup = Setup::new("accounts-once", News::Clean);
        setup.toss.route(
            "GET",
            "/api/v1/accounts",
            None,
            vec![
                FakeTossReply::ok(&json!({"result": [
                    {"accountNo": ACCOUNT_PLAIN, "accountSeq": 413_i64, "accountType": "BROKERAGE"}
                ]})),
                FakeTossReply::ok(&accounts()),
            ],
        );
        route_holdings(
            &setup,
            &[
                holding_item("005930", "삼성전자", "10"),
                holding_item("000660", "SK하이닉스", "10"),
            ],
        );
        let outcome = setup.sync();
        assert_clean_run(&outcome);
        let listed = setup
            .toss
            .requests()
            .iter()
            .filter(|request| request.path() == "/api/v1/accounts")
            .count();
        assert_eq!(listed, 1);
        assert_eq!(
            setup.active("현재 보유"),
            vec!["계좌 1|KR|000660", "계좌 1|KR|005930"]
        );
        setup.assert_nothing_leaked(&outcome);
    }

    fn rename_sent(seen: &testkit::FakeNotionRequest) -> bool {
        seen.verb != "GET"
            && seen.path.starts_with("/v1/data_sources/")
            && !seen.path.ends_with("/query")
    }

    fn transaction_kind(name: &str) -> Value {
        column_schema(application::SinkTable::Transactions, name).expect("kind")
    }

    fn legacy_trade_schema() -> Value {
        let mut schema = Map::new();
        for name in column_names(application::SinkTable::Transactions) {
            let (shown, kind) = match name {
                TRADE_TIME_PROPERTY => (LEGACY_TRADE_TIME_PROPERTY, json!({"date": {}})),
                KEY_PROPERTY => (name, json!({"title": {}})),
                _ => (name, transaction_kind(name)),
            };
            schema.insert(String::from(shown), kind);
        }
        Value::Object(schema)
    }

    #[test]
    fn a_rename_failing_in_sync_preparation_fails_only_the_trade_table() {
        let probe = Setup::new("rename-probe", News::Clean);
        probe
            .notion
            .add_database_with_schema(TEST_PAGE, "거래 내역", &legacy_trade_schema());
        assert_eq!(probe.sync().exit, CollectExit::Success);
        let number = probe
            .notion
            .requests()
            .iter()
            .position(rename_sent)
            .expect("rename")
            .saturating_add(1);

        let setup = Setup::new("rename-fails", News::Clean);
        setup
            .notion
            .add_database_with_schema(TEST_PAGE, "거래 내역", &legacy_trade_schema());
        for attempt in 0..3 {
            setup
                .notion
                .inject(number + attempt, testkit::FakeNotionFault::Status(503));
        }
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stdout
        );
        let rows = setup.row_counts();
        assert_eq!(rows["거래 내역"], 0, "{rows:?}");
        for title in ["현재 보유", "보유 스냅샷", "일별 시세", "공시", "뉴스"] {
            assert_ne!(rows[title], 0, "{title} {rows:?}");
        }
        let logs = setup.notion.active_rows(TEST_PAGE, "실행 기록");
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].properties["결과"]["select"]["name"], "일부 실패");
        assert!(
            outcome
                .stderr
                .contains("노션 DB '거래 내역'의 열 이름을 바꾸지 못했습니다."),
            "{}",
            outcome.stderr
        );
        let schema = setup
            .notion
            .database_schema(TEST_PAGE, "거래 내역")
            .expect("schema");
        assert!(schema.get(LEGACY_TRADE_TIME_PROPERTY).is_some(), "{schema}");

        let again = setup.sync();
        assert_eq!(again.exit, CollectExit::Success, "{}", again.stderr);
        assert_ne!(setup.row_counts()["거래 내역"], 0);
    }

    fn hand_line(name: &str, execution: &str) -> String {
        format!(
            "{{\"kind\":\"transaction\",\"execution_id\":\"{execution}\",\"processed_at\":\"2025-01-15T06:10:00+09:00\",\"account\":\"계좌 1\",\"name\":\"{name}\",\"symbol\":\"005930\",\"market\":\"KR\",\"side\":\"buy\",\"quantity\":\"1\",\"price\":\"70000\",\"amount\":\"70000\",\"fee_tax\":null,\"currency\":null}}\n"
        )
    }

    #[test]
    fn trade_lines_with_hand_written_names_are_held_back_at_load() {
        let setup = Setup::new("hand-names", News::Clean);
        assert_eq!(setup.sync().exit, CollectExit::Success);
        let path = setup.toss_dir().join("transaction.jsonl");
        let mut text = std::fs::read_to_string(&path).expect("trades");
        let names = [
            "메모 98ㅡ7654ㅡ37ㅡ731",
            "메모 98 ㅡ 7654 ㅡ 37 ㅡ 731",
            "메모 끝 37731",
            "메모 끝 7731",
        ];
        for (index, name) in names.iter().enumerate() {
            text.push_str(&hand_line(name, &format!("hand-{index}")));
        }
        std::fs::write(&path, text).expect("write");
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stderr
        );
        assert!(
            outcome.stdout.contains("  보내지 않음: 계좌번호 일치 4\n"),
            "{}",
            outcome.stdout
        );
        assert_notion_lacks(&setup, &names);
        assert_notion_lacks(&setup, &["hand-0", "hand-1", "hand-2", "hand-3"]);
    }

    fn create_number(setup: &Setup, title: &str) -> usize {
        setup
            .notion
            .requests()
            .iter()
            .position(|seen| seen.path == "/v1/databases" && seen.body.contains(title))
            .expect("create")
            .saturating_add(1)
    }

    fn sync_failing_create(name: &str, title: &str) -> (Setup, Outcome) {
        let probe = Setup::new(&format!("{name}-probe"), News::Clean);
        assert_eq!(probe.sync().exit, CollectExit::Success);
        let number = create_number(&probe, title);
        let setup = Setup::new(name, News::Clean);
        setup
            .notion
            .inject(number, testkit::FakeNotionFault::Status(400));
        let outcome = setup.sync();
        assert_eq!(
            outcome.exit,
            CollectExit::LoadPartiallyFailed,
            "{}",
            outcome.stdout
        );
        (setup, outcome)
    }

    fn assert_not_made(outcome: &Outcome, title: &str) {
        assert!(
            outcome
                .stderr
                .contains(&format!("노션 DB '{title}'를 만들지 못했습니다.")),
            "{}",
            outcome.stderr
        );
    }

    #[test]
    fn a_table_that_cannot_be_made_in_sync_preparation_fails_only_its_load() {
        let (setup, outcome) = sync_failing_create("make-news-fails", "뉴스");
        let rows = setup.row_counts();
        assert_eq!(rows["뉴스"], 0, "{rows:?}");
        for title in ["현재 보유", "보유 스냅샷", "거래 내역", "일별 시세", "공시"]
        {
            assert_ne!(rows[title], 0, "{title} {rows:?}");
        }
        let logs = setup.notion.active_rows(TEST_PAGE, "실행 기록");
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].properties["결과"]["select"]["name"], "일부 실패");
        assert_not_made(&outcome, "뉴스");

        let again = setup.sync();
        assert_eq!(again.exit, CollectExit::Success, "{}", again.stderr);
        assert_ne!(setup.row_counts()["뉴스"], 0);
    }

    #[test]
    fn a_run_log_table_that_cannot_be_made_still_loads_and_reports_the_missing_record() {
        let (setup, outcome) = sync_failing_create("make-log-fails", "실행 기록");
        let rows = setup.row_counts();
        for title in LOADED_TABLES {
            assert_ne!(rows[title], 0, "{title} {rows:?}");
        }
        assert!(
            outcome.stderr.contains("실행 기록을 남기지 못했습니다."),
            "{}",
            outcome.stderr
        );
        assert_not_made(&outcome, "실행 기록");
    }

    mod summary_sync {
        use notion_sink::{
            CASH_PROPERTY, LEGACY_CASH_PROPERTY, LEGACY_WEIGHT_PROPERTY, WEIGHT_PROPERTY,
            column_names, column_schema,
        };
        use serde_json::{Map, Value, json};
        use stock_collect::exit::CollectExit;
        use testkit::{FakeNotion, FakeNotionFault, FakeNotionRow, FakeTossReply};

        use super::{
            DATA_PAGE, FULL_ENV, NOTION_TOKEN, News, Platform, Setup, TEST_PAGE, load_from, ok,
            run_on,
        };

        const SUMMARY: &str = "계좌 요약";
        const ADDED_HOLDING: [&str; 2] = ["종목", "쏠림"];
        const ADDED_SUMMARY: [&str; 3] = ["환율", "환율 기준 시각", "오늘 손익(원)"];

        fn route_dollars(setup: &Setup, krw: &str) {
            setup.toss.route(
                "GET",
                "/api/v1/buying-power",
                Some("currency=KRW"),
                ok(&json!({"result": {"currency": "KRW", "cashBuyingPower": krw}})),
            );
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
                    "validFrom": "2026-03-26T09:00:00+09:00", "validUntil": "2026-03-27T09:00:00+09:00"}})),
            );
        }

        fn only_summary(notion: &FakeNotion) -> FakeNotionRow {
            let rows = notion.active_rows(TEST_PAGE, SUMMARY);
            assert_eq!(rows.len(), 1, "{rows:?}");
            rows.into_iter().next().expect("summary row")
        }

        fn number(row: &FakeNotionRow, name: &str) -> Value {
            row.properties
                .pointer(&format!("/{name}/number"))
                .cloned()
                .unwrap_or(Value::Null)
        }

        #[test]
        fn sync_keeps_one_summary_row_a_day_updates_it_and_leaks_no_account_number() {
            let setup = Setup::new("summary-sync", News::Clean);
            route_dollars(&setup, "5000000");
            let first = setup.sync();
            assert_eq!(
                first.exit,
                CollectExit::Success,
                "{}\n{}",
                first.stdout,
                first.stderr
            );
            let row = only_summary(&setup.notion);
            assert_eq!(row.key, "2026-03-26|계좌 1");
            assert_eq!(number(&row, CASH_PROPERTY), json!(5_135_725.0_f64));
            assert_eq!(number(&row, "총평가금액(원)"), json!(1_440_000.0_f64));
            assert_eq!(number(&row, "총자산(원)"), json!(6_575_725.0_f64));
            assert_eq!(number(&row, "환율"), json!(1350.5_f64));
            assert_eq!(
                row.properties.pointer("/환율 기준 시각/date/start"),
                Some(&json!("2026-03-26T09:00:00+09:00"))
            );
            assert_eq!(number(&row, "실현 손익(원)"), Value::Null);
            let holdings = setup.notion.active_rows(TEST_PAGE, "현재 보유");
            assert_eq!(holdings.len(), 2);
            for holding in &holdings {
                assert!(
                    holding.properties.pointer("/종목/select/name").is_some(),
                    "{holding:?}"
                );
                assert!(
                    holding.properties.pointer("/쏠림/select/name").is_some(),
                    "{holding:?}"
                );
            }
            setup.assert_nothing_leaked(&first);

            route_dollars(&setup, "6000000");
            let second = setup.sync();
            assert_eq!(second.exit, CollectExit::Success, "{}", second.stderr);
            let updated = only_summary(&setup.notion);
            assert_eq!(updated.id, row.id);
            assert_eq!(number(&updated, CASH_PROPERTY), json!(6_135_725.0_f64));
            assert_eq!(
                setup.notion.rows(TEST_PAGE, SUMMARY).len(),
                1,
                "no archived or duplicate summary rows"
            );
            let summary_lines =
                std::fs::read_to_string(setup.toss_dir().join("account_summary.jsonl"))
                    .expect("summary file");
            assert_eq!(summary_lines.lines().count(), 1);
            setup.assert_nothing_leaked(&second);
        }

        #[test]
        fn notion_load_from_the_toss_folder_keeps_one_summary_row() {
            let setup = Setup::new("summary-from", News::Clean);
            route_dollars(&setup, "5000000");
            assert_eq!(setup.sync().exit, CollectExit::Success);
            let fresh = FakeNotion::start(NOTION_TOKEN, &[DATA_PAGE, TEST_PAGE]).expect("notion");
            let platform = Platform {
                notion_port: fresh.port(),
                ..setup.platform()
            };
            let (init, _shown) = run_on(&platform, &["notion-init", "--target", "test"]);
            assert_eq!(init, CollectExit::Success);
            let (first, first_out) = load_from(&platform, &setup.toss_dir());
            assert_eq!(first, CollectExit::Success, "{first_out}");
            assert!(
                first_out.contains("계좌 요약: 추가 1, 갱신 0"),
                "{first_out}"
            );
            let row = only_summary(&fresh);
            let (again, again_out) = load_from(&platform, &setup.toss_dir());
            assert_eq!(again, CollectExit::Success, "{again_out}");
            assert!(
                again_out.contains("계좌 요약: 추가 0, 갱신 1"),
                "{again_out}"
            );
            assert_eq!(only_summary(&fresh).id, row.id);
            assert_eq!(
                number(&only_summary(&fresh), CASH_PROPERTY),
                json!(5_135_725.0_f64)
            );
        }

        const LEGACY_NAMES: [(&str, &str); 5] = [
            (CASH_PROPERTY, LEGACY_CASH_PROPERTY),
            (WEIGHT_PROPERTY, LEGACY_WEIGHT_PROPERTY),
            ("최대 종목 비중(보유 대비, %)", "최대 종목 비중(%)"),
            ("상위 3종목 합(보유 대비, %)", "상위 3종목 합(%)"),
            ("최대 섹터 비중(보유 대비, %)", "최대 섹터 비중(%)"),
        ];

        fn legacy_column(table: application::SinkTable, name: &'static str) -> (String, Value) {
            let shown = LEGACY_NAMES
                .iter()
                .find(|(current, _legacy)| *current == name)
                .map_or(name, |(_current, legacy)| *legacy);
            let kind = column_schema(table, shown).expect("kind");
            (String::from(shown), kind)
        }

        fn legacy_schema(table: application::SinkTable, added: &[&str]) -> Value {
            let schema: Map<String, Value> = column_names(table)
                .into_iter()
                .filter(|name| !added.contains(name))
                .map(|name| legacy_column(table, name))
                .collect();
            Value::Object(schema)
        }

        fn add_legacy_tables(notion: &FakeNotion) {
            notion.add_database_with_schema(
                TEST_PAGE,
                "현재 보유",
                &legacy_schema(application::SinkTable::CurrentHoldings, &ADDED_HOLDING),
            );
            notion.add_database_with_schema(
                TEST_PAGE,
                "보유 스냅샷",
                &legacy_schema(application::SinkTable::HoldingSnapshots, &ADDED_HOLDING),
            );
            notion.add_database_with_schema(
                TEST_PAGE,
                SUMMARY,
                &legacy_schema(application::SinkTable::AccountSummaries, &ADDED_SUMMARY),
            );
        }

        fn column_patches(notion: &FakeNotion) -> usize {
            notion
                .requests()
                .iter()
                .filter(|seen| seen.verb == "PATCH" && seen.path.starts_with("/v1/data_sources/"))
                .count()
        }

        fn assert_current_columns(notion: &FakeNotion) {
            for (title, table) in [
                ("현재 보유", application::SinkTable::CurrentHoldings),
                ("보유 스냅샷", application::SinkTable::HoldingSnapshots),
                (SUMMARY, application::SinkTable::AccountSummaries),
            ] {
                let schema = notion.database_schema(TEST_PAGE, title).expect("schema");
                let names: Vec<&String> = schema.as_object().expect("object").keys().collect();
                let mut expected: Vec<&str> = column_names(table);
                expected.sort_unstable();
                let mut found: Vec<&str> = names.iter().map(|name| name.as_str()).collect();
                found.sort_unstable();
                assert_eq!(found, expected, "{title}");
            }
        }

        #[test]
        fn notion_init_renames_cash_and_adds_columns_once() {
            let setup = Setup::new("summary-columns", News::Clean);
            add_legacy_tables(&setup.notion);
            let first = setup.run_words(FULL_ENV, &["notion-init", "--target", "test"]);
            assert_eq!(first.exit, CollectExit::Success, "{}", first.stderr);
            assert_eq!(
                first.stdout,
                "노션 DB: 새로 만든 것 5개, 있던 것 3개\n노션 DB 열 이름 바꿈: 6개\n노션 DB 열 추가: 7개\n"
            );
            assert_current_columns(&setup.notion);
            let patches = column_patches(&setup.notion);
            assert_eq!(patches, 9);
            let second = setup.run_words(FULL_ENV, &["notion-init", "--target", "test"]);
            assert_eq!(second.exit, CollectExit::Success, "{}", second.stderr);
            assert_eq!(second.stdout, "노션 DB: 새로 만든 것 0개, 있던 것 8개\n");
            assert_eq!(column_patches(&setup.notion), patches);
            assert_current_columns(&setup.notion);
        }

        #[test]
        fn notion_load_from_renames_and_adds_columns_once_before_loading() {
            let setup = Setup::new("summary-columns-load", News::Clean);
            route_dollars(&setup, "5000000");
            assert_eq!(setup.sync().exit, CollectExit::Success);
            let legacy = FakeNotion::start(NOTION_TOKEN, &[DATA_PAGE, TEST_PAGE]).expect("notion");
            add_legacy_tables(&legacy);
            for title in ["거래 내역", "일별 시세", "공시", "뉴스", "실행 기록"] {
                legacy.add_database(TEST_PAGE, title);
            }
            let platform = Platform {
                notion_port: legacy.port(),
                ..setup.platform()
            };
            let (first, first_out) = load_from(&platform, &setup.toss_dir());
            assert_eq!(first, CollectExit::Success, "{first_out}");
            assert_current_columns(&legacy);
            let patches = column_patches(&legacy);
            assert_eq!(patches, 9);
            assert_eq!(
                number(&only_summary(&legacy), CASH_PROPERTY),
                json!(5_135_725.0_f64)
            );
            let (again, again_out) = load_from(&platform, &setup.toss_dir());
            assert_eq!(again, CollectExit::Success, "{again_out}");
            assert_eq!(column_patches(&legacy), patches);
            assert_eq!(legacy.active_rows(TEST_PAGE, SUMMARY).len(), 1);
        }

        fn plain_column(name: &'static str) -> (String, Value) {
            let kind = column_schema(application::SinkTable::AccountSummaries, name).expect("kind");
            (String::from(name), kind)
        }

        fn summary_without_new_columns() -> Value {
            let schema: Map<String, Value> = column_names(application::SinkTable::AccountSummaries)
                .into_iter()
                .filter(|name| !ADDED_SUMMARY.contains(name))
                .map(plain_column)
                .collect();
            Value::Object(schema)
        }

        #[test]
        fn a_column_add_failing_in_sync_preparation_fails_only_the_summary_table() {
            let probe = Setup::new("add-probe", News::Clean);
            probe.notion.add_database_with_schema(
                TEST_PAGE,
                SUMMARY,
                &summary_without_new_columns(),
            );
            assert_eq!(probe.sync().exit, CollectExit::Success);
            let number = probe
                .notion
                .requests()
                .iter()
                .position(|seen| seen.verb == "PATCH" && seen.path.starts_with("/v1/data_sources/"))
                .expect("add")
                .saturating_add(1);

            let setup = Setup::new("add-fails", News::Clean);
            setup.notion.add_database_with_schema(
                TEST_PAGE,
                SUMMARY,
                &summary_without_new_columns(),
            );
            for attempt in 0..3 {
                setup
                    .notion
                    .inject(number + attempt, FakeNotionFault::Status(503));
            }
            let outcome = setup.sync();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert_eq!(setup.notion.active_rows(TEST_PAGE, SUMMARY).len(), 0);
            assert_ne!(setup.row_counts()["현재 보유"], 0);
            assert!(
                outcome
                    .stderr
                    .contains("노션 DB '계좌 요약'에 새 열을 추가하지 못했습니다."),
                "{}",
                outcome.stderr
            );

            let again = setup.sync();
            assert_eq!(again.exit, CollectExit::Success, "{}", again.stderr);
            assert_eq!(setup.notion.active_rows(TEST_PAGE, SUMMARY).len(), 1);
            let schema = setup
                .notion
                .database_schema(TEST_PAGE, SUMMARY)
                .expect("schema");
            for name in ADDED_SUMMARY {
                assert!(schema.get(name).is_some(), "{name} {schema}");
            }
        }

        fn current_schema(table: application::SinkTable) -> Map<String, Value> {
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

        fn add_current_holdings(notion: &FakeNotion) {
            notion.add_database_with_schema(
                TEST_PAGE,
                "현재 보유",
                &Value::Object(current_schema(application::SinkTable::CurrentHoldings)),
            );
        }

        fn holdings_source_lookup(notion: &FakeNotion) -> usize {
            let (id, _trash) = notion
                .databases(TEST_PAGE, "현재 보유")
                .into_iter()
                .next()
                .expect("table");
            notion
                .requests()
                .iter()
                .position(|seen| seen.verb == "GET" && seen.path == format!("/v1/databases/{id}"))
                .expect("lookup")
                .saturating_add(1)
        }

        #[test]
        fn a_data_source_read_failing_in_sync_preparation_is_reported_as_a_column_check() {
            let probe = Setup::new("check-probe", News::Clean);
            add_current_holdings(&probe.notion);
            assert_eq!(probe.sync().exit, CollectExit::Success);
            let number = holdings_source_lookup(&probe.notion);

            let setup = Setup::new("check-fails", News::Clean);
            add_current_holdings(&setup.notion);
            for attempt in 0..3 {
                setup
                    .notion
                    .inject(number + attempt, FakeNotionFault::Status(503));
            }
            let outcome = setup.sync();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert!(
                outcome.stderr.contains(
                    "노션 DB '현재 보유'의 열을 점검하지 못했습니다. 노션 서버 오류(5xx)가 재시도 한도 뒤에도 계속됐습니다. 다시 실행하면 마저 점검합니다."
                ),
                "{}",
                outcome.stderr
            );
            assert!(!outcome.stderr.contains("열 이름을"), "{}", outcome.stderr);
            assert_eq!(setup.row_counts()["현재 보유"], 0);

            let again = setup.sync();
            assert_eq!(again.exit, CollectExit::Success, "{}", again.stderr);
            assert_ne!(setup.row_counts()["현재 보유"], 0);
        }

        #[test]
        fn a_same_name_column_of_another_kind_fails_only_that_table_with_guidance() {
            let setup = Setup::new("column-kind", News::Clean);
            let mut schema = current_schema(application::SinkTable::AccountSummaries);
            let _replaced = schema.insert(String::from("환율"), json!({"rich_text": {}}));
            setup
                .notion
                .add_database_with_schema(TEST_PAGE, SUMMARY, &Value::Object(schema));
            for _run in 0_u8..2 {
                let outcome = setup.sync();
                assert_eq!(
                    outcome.exit,
                    CollectExit::LoadPartiallyFailed,
                    "{}",
                    outcome.stdout
                );
                assert!(
                    outcome.stderr.contains(
                        "노션 DB '계좌 요약'의 열을 점검하다 멈췄습니다. 이름은 같지만 종류(숫자·선택·날짜 등)가 다른 열이 있습니다."
                    ),
                    "{}",
                    outcome.stderr
                );
                assert_eq!(setup.notion.active_rows(TEST_PAGE, SUMMARY).len(), 0);
                assert_ne!(setup.row_counts()["현재 보유"], 0);
            }
            let kept = setup
                .notion
                .database_schema(TEST_PAGE, SUMMARY)
                .expect("schema");
            assert_eq!(kept["환율"], json!({"rich_text": {}}));
            assert_eq!(column_patches(&setup.notion), 0);
        }

        #[test]
        fn a_sync_without_a_rate_keeps_the_notion_summary_and_holdings_from_the_last_run() {
            let setup = Setup::new("summary-no-rate", News::Clean);
            route_dollars(&setup, "5000000");
            assert_eq!(setup.sync().exit, CollectExit::Success);
            let filled = only_summary(&setup.notion);
            let holdings = setup.notion.active_rows(TEST_PAGE, "현재 보유");
            route_dollars(&setup, "6000000");
            setup.toss.route(
                "GET",
                "/api/v1/exchange-rate",
                None,
                vec![FakeTossReply::status(503, &json!({"error": {"code": "unavailable"}})); 8],
            );
            let outcome = setup.sync();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            let kept = only_summary(&setup.notion);
            assert_eq!(kept.properties, filled.properties);
            assert_eq!(number(&kept, CASH_PROPERTY), json!(5_135_725.0_f64));
            let still = setup.notion.active_rows(TEST_PAGE, "현재 보유");
            assert_eq!(still.len(), holdings.len());
            for (before, after) in holdings.iter().zip(&still) {
                assert_eq!(after.properties, before.properties);
            }
        }

        #[test]
        fn notion_load_from_a_folder_reports_a_mistyped_column_without_a_retry_hint() {
            let setup = Setup::new("from-mistyped", News::Clean);
            let mut schema = current_schema(application::SinkTable::AccountSummaries);
            let _replaced = schema.insert(String::from("환율"), json!({"rich_text": {}}));
            setup
                .notion
                .add_database_with_schema(TEST_PAGE, SUMMARY, &Value::Object(schema));
            assert_eq!(setup.sync().exit, CollectExit::LoadPartiallyFailed);
            let folder = setup.toss_dir();
            let outcome = setup.run_words(
                FULL_ENV,
                &[
                    "notion-load",
                    "--target",
                    "test",
                    "--from",
                    folder.to_str().expect("utf8"),
                ],
            );
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert!(
                outcome.stderr.contains(
                    "노션 DB '계좌 요약'의 열을 점검하다 멈췄습니다. 이름은 같지만 종류(숫자·선택·날짜 등)가 다른 열이 있습니다."
                ),
                "{}",
                outcome.stderr
            );
            assert!(
                !outcome.stderr.contains("다시 실행하면 빠진 행만 채웁니다"),
                "{}",
                outcome.stderr
            );
            assert_eq!(setup.notion.active_rows(TEST_PAGE, SUMMARY).len(), 0);
        }

        #[test]
        fn an_old_column_name_of_another_kind_is_ignored_once_the_new_name_exists() {
            let setup = Setup::new("old-name-kind", News::Clean);
            let mut schema = current_schema(application::SinkTable::AccountSummaries);
            let _added = schema.insert(
                String::from("최대 종목 비중(%)"),
                json!({"formula": {"expression": "1"}}),
            );
            setup
                .notion
                .add_database_with_schema(TEST_PAGE, SUMMARY, &Value::Object(schema));
            let outcome = setup.sync();
            assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stderr);
            assert_eq!(setup.notion.active_rows(TEST_PAGE, SUMMARY).len(), 1);
            let kept = setup
                .notion
                .database_schema(TEST_PAGE, SUMMARY)
                .expect("schema");
            assert_eq!(
                kept["최대 종목 비중(%)"],
                json!({"formula": {"expression": "1"}})
            );
        }

        fn mistyped_summary(name: &str) -> Setup {
            let setup = Setup::new(name, News::Clean);
            let mut schema = current_schema(application::SinkTable::AccountSummaries);
            let _replaced = schema.insert(String::from("환율"), json!({"rich_text": {}}));
            setup
                .notion
                .add_database_with_schema(TEST_PAGE, SUMMARY, &Value::Object(schema));
            setup
        }

        fn mistyped_notice(stderr: &str) -> bool {
            stderr.contains(
                "노션 DB '계좌 요약'의 열을 점검하다 멈췄습니다. 이름은 같지만 종류(숫자·선택·날짜 등)가 다른 열이 있습니다.",
            )
        }

        const MOVED_DATE: &str = "2025-12-31";

        fn held_back_rows(setup: &Setup) {
            assert_eq!(setup.sync().exit, CollectExit::LoadPartiallyFailed);
            let dir = setup.toss_dir();
            let summary = dir.join("account_summary.jsonl");
            let mut text = std::fs::read_to_string(&summary).expect("summary");
            text.push_str("not json\n");
            std::fs::write(&summary, text).expect("summary");
            let prices = dir.join("daily_price.jsonl");
            let mut lines = std::fs::read_to_string(&prices).expect("prices");
            let mut moved: Value =
                serde_json::from_str(lines.lines().next().expect("price")).expect("json");
            moved["date"] = json!(MOVED_DATE);
            lines.push_str(&moved.to_string());
            lines.push('\n');
            std::fs::write(&prices, lines).expect("prices");
        }

        fn load_toss_folder(setup: &Setup) -> super::Outcome {
            let folder = setup.toss_dir();
            setup.run_words(
                FULL_ENV,
                &[
                    "notion-load",
                    "--target",
                    "test",
                    "--from",
                    folder.to_str().expect("utf8"),
                ],
            )
        }

        #[test]
        fn a_retry_hint_for_another_table_survives_rows_held_in_a_mistyped_table() {
            let probe = mistyped_summary("held-probe");
            held_back_rows(&probe);
            assert_eq!(
                load_toss_folder(&probe).exit,
                CollectExit::LoadPartiallyFailed
            );
            let number = probe
                .notion
                .requests()
                .iter()
                .position(|seen| {
                    seen.verb == "POST"
                        && seen.path == "/v1/pages"
                        && seen.body.contains(MOVED_DATE)
                })
                .expect("moved price")
                .saturating_add(1);

            let setup = mistyped_summary("held-retry");
            held_back_rows(&setup);
            setup.notion.inject(number, FakeNotionFault::Status(400));
            let outcome = load_toss_folder(&setup);
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            let prices = outcome
                .stdout
                .lines()
                .find(|line| line.trim_start().starts_with("일별 시세:"))
                .expect("prices line");
            assert!(prices.contains(", 실패 1,"), "{}", outcome.stdout);
            assert!(mistyped_notice(&outcome.stderr), "{}", outcome.stderr);
            assert!(
                outcome
                    .stderr
                    .contains("같은 입력으로 다시 실행하면 빠진 행만 채웁니다."),
                "{}",
                outcome.stderr
            );
        }

        #[test]
        fn a_mistyped_notice_is_shown_even_when_the_run_log_fails() {
            let probe = mistyped_summary("log-probe");
            let first = probe.sync();
            assert!(mistyped_notice(&first.stderr), "{}", first.stderr);
            let number = probe
                .notion
                .requests()
                .iter()
                .position(|seen| {
                    seen.verb == "POST"
                        && seen.path == "/v1/databases"
                        && seen.body.contains("실행 기록")
                })
                .expect("run log table")
                .saturating_add(1);

            let setup = mistyped_summary("log-fails");
            setup.notion.inject(number, FakeNotionFault::Status(400));
            let outcome = setup.sync();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stderr
            );
            assert!(
                outcome.stderr.contains("실행 기록을 남기지 못했습니다."),
                "{}",
                outcome.stderr
            );
            assert!(mistyped_notice(&outcome.stderr), "{}", outcome.stderr);
        }
    }
}
