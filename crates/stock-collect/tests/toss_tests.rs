#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::fmt::Write as _;
    use std::fs::File;
    use std::future::Future;
    use std::path::{Path, PathBuf};
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
    use std::time::Duration;

    use application::SecretValue;
    use broker_toss::{RequestWait, TossEndpoint};
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use serde_json::{Value, json};
    use stock_collect::cli::{CliArgument, CliError, Command, TossOptions, parse_args};
    use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
    use stock_collect::exit::CollectExit;
    use stock_collect::notion::{ClockUnavailable, CollectPlatform, NotionRuntime, WallClock};
    use stock_collect::records::parse_jsonl;
    use stock_collect::toss::{TossRuntime, default_out_dir};
    use stock_collect::toss_lock::{
        DESKTOP_RUNNING_CONTENT, DESKTOP_STOPPED_CONTENT, SMOKE_RUNNING_CONTENT,
        SMOKE_STOPPED_CONTENT, default_lock_path,
    };
    use testkit::{FakeToss, FakeTossReply, FakeTossRequest};

    const CLIENT_ID: &str = "cid-qzxMARKERid-4417";
    const CLIENT_SECRET: &str = "csec-hgfMARKERsecret-9921";
    const ACCESS_TOKEN: &str = "tok-wvuMARKERaccess-5530";
    const ACCOUNT_PLAIN: &str = "98765437731";
    const ACCOUNT_SEPARATED: &str = "987-65-437731";
    const OTHER_PLAIN: &str = "55501234568";
    const OTHER_SEPARATED: &str = "555-01-234568";
    const BASE_SECONDS: i64 = 1_774_486_800;

    const SOURCE_FILES: [&str; 7] = [
        "current_holdings.jsonl",
        "holding_snapshot.jsonl",
        "account.jsonl",
        "transaction.jsonl",
        "daily_price.jsonl",
        "instrument.jsonl",
        "market_calendar.jsonl",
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
    }

    impl WallClock for VirtualTime {
        fn read(&self) -> Result<Timestamp, ClockUnavailable> {
            Ok(self.at())
        }
    }

    impl RequestWait for VirtualTime {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(async move {
                self.0.fetch_add(
                    i64::try_from(duration.as_nanos()).expect("duration"),
                    Ordering::SeqCst,
                );
            })
        }
    }

    struct Env {
        id: Option<&'static str>,
        secret: Option<&'static str>,
    }

    impl EnvSource for Env {
        fn read(&self, variable: CollectEnvVar) -> EnvReading {
            let value = match variable {
                CollectEnvVar::TossClientId => self.id,
                CollectEnvVar::TossClientSecret => self.secret,
                CollectEnvVar::DartApiKey
                | CollectEnvVar::FredApiKey
                | CollectEnvVar::NotionToken => None,
            };
            value.map_or(EnvReading::Unset, |text| {
                EnvReading::Set(SecretValue::new(text.as_bytes().to_vec()))
            })
        }
    }

    const FULL_ENV: Env = Env {
        id: Some(CLIENT_ID),
        secret: Some(CLIENT_SECRET),
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = testkit::canonical_temp_dir().expect("temp").join(format!(
                "stock-collect-toss-{name}-{}-{}",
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

        fn toss_runtime(&self) -> Option<TossRuntime> {
            let shared_clock = Arc::clone(&self.time);
            let shared_wait = Arc::clone(&self.time);
            let clock: Arc<dyn WallClock> = shared_clock;
            let wait: Arc<dyn RequestWait> = shared_wait;
            Some(TossRuntime {
                home: Some(self.home.clone()),
                lock_path: Some(default_lock_path(&self.home)),
                clock,
                wait,
                endpoint: TossEndpoint::local(self.port).expect("loopback"),
            })
        }
    }

    struct Setup {
        fake: FakeToss,
        scratch: Scratch,
    }

    struct Outcome {
        exit: CollectExit,
        stdout: String,
        stderr: String,
    }

    fn ok(body: &Value) -> Vec<FakeTossReply> {
        vec![FakeTossReply::ok(body)]
    }

    fn accounts() -> Value {
        json!({"result": [
            {"accountNo": ACCOUNT_PLAIN, "accountSeq": 413, "accountType": "BROKERAGE", "accountNoDisplay": ACCOUNT_SEPARATED},
            {"accountNo": OTHER_PLAIN, "accountSeq": 520, "accountType": "PENSION_SAVINGS", "accountNoDisplay": OTHER_SEPARATED}
        ]})
    }

    fn holdings() -> Value {
        json!({"result": {
            "accountNo": ACCOUNT_SEPARATED,
            "totalPurchaseAmount": {"krw": "7300000", "usd": "1553"},
            "marketValue": {"amount": {"krw": "8100000", "usd": "1785"}, "amountAfterCost": {"krw": "7950000", "usd": "1771.43"}},
            "profitLoss": {"amount": {"krw": "800000", "usd": "232"}, "amountAfterCost": {"krw": "650000", "usd": "218.43"}, "rate": "0.1095", "rateAfterCost": "0.089"},
            "dailyProfitLoss": {"amount": {"krw": "110000", "usd": "25"}, "rate": "0.0137"},
            "items": [
                {"symbol": "005930", "name": "삼성전자", "marketCountry": "KR", "currency": "KRW", "quantity": "100", "lastPrice": "72000", "averagePurchasePrice": "65000",
                 "marketValue": {"purchaseAmount": "6500000", "amount": "7200000", "amountAfterCost": "7050000"},
                 "profitLoss": {"amount": "700000", "amountAfterCost": "550000", "rate": "0.1077", "rateAfterCost": "0.0846"},
                 "dailyProfitLoss": {"amount": "100000", "rate": "0.0141"}, "cost": {"commission": "14400", "tax": "135600"}},
                {"symbol": "000660", "name": format!("메모 {ACCOUNT_SEPARATED}"), "marketCountry": "KR", "currency": "KRW", "quantity": "10", "lastPrice": "90000", "averagePurchasePrice": "80000",
                 "marketValue": {"purchaseAmount": "800000", "amount": "900000", "amountAfterCost": "890000"},
                 "profitLoss": {"amount": "100000", "amountAfterCost": "90000", "rate": "0.125", "rateAfterCost": "0.1125"},
                 "dailyProfitLoss": {"amount": "10000", "rate": "0.0112"}, "cost": {"commission": "1800", "tax": "8200"}},
                {"symbol": "AAPL", "name": "Apple Inc.", "marketCountry": "US", "currency": "USD", "quantity": "10", "lastPrice": "178.5", "averagePurchasePrice": "155.3",
                 "marketValue": {"purchaseAmount": "1553", "amount": "1785", "amountAfterCost": "1771.43"},
                 "profitLoss": {"amount": "232", "amountAfterCost": "218.43", "rate": "0.1494", "rateAfterCost": "0.1406"},
                 "dailyProfitLoss": {"amount": "25", "rate": "0.0142"}, "cost": {"commission": "3.57", "tax": "10"}}
            ]
        }})
    }

    fn trade(
        kind: &str,
        market: &str,
        symbol: &str,
        figures: [&str; 5],
        moment: [&str; 2],
    ) -> Value {
        let [settled, when] = moment;
        let [quantity, price, amount, commission, tax] = figures;
        let currency = if market == "KR" { "KRW" } else { "USD" };
        let isin = if market == "KR" {
            "KR7005930003"
        } else {
            "US0378331005"
        };
        json!({"transactionType": kind, "marketCountry": market, "currency": currency, "symbol": symbol,
               "assetClass": "STOCK", "isinCode": isin, "quantity": quantity, "filledPrice": price, "amount": amount,
               "commission": commission, "tax": tax, "netAmount": amount, "exchangeRate": null,
               "settlementDate": settled, "settled": true, "transactionTime": when, "isCancellation": false,
               "accountNo": ACCOUNT_PLAIN})
    }

    fn transactions() -> Value {
        let pending = json!({"transactionType": "BUY", "marketCountry": "US", "currency": "USD", "symbol": "AAPL",
            "assetClass": "STOCK", "isinCode": "US0378331005", "quantity": "3", "filledPrice": null, "amount": "567.36",
            "commission": "0.57", "tax": "0", "netAmount": "567.93", "exchangeRate": null,
            "settlementDate": "2026-03-27", "settled": false, "transactionTime": null, "isCancellation": false});
        json!({"result": {"transactions": [
            pending,
            trade("BUY", "US", "AAPL", ["3", "189.12", "567.36", "0.57", "0"], ["2026-03-20", "2026-03-20T06:30:00+09:00"]),
            trade("SELL", "KR", "005930", ["10", "71000", "710000", "1420", "1420"], ["2026-03-19", "2026-03-19T10:15:00+09:00"]),
            trade("BUY", "KR", "005930", ["1", "70000", "70000", "140", "0"], ["2026-03-18", "2026-03-18T09:01:02+09:00"]),
            trade("BUY", "KR", "005930", ["1", "70000", "70000", "140", "0"], ["2026-03-18", "2026-03-18T09:01:02+09:00"])
        ], "nextCursor": null, "hasNext": false}})
    }

    fn candles(currency: &str, prices: [&str; 3]) -> Value {
        let [today, yesterday, before] = prices;
        json!({"result": {"candles": [
            {"timestamp": "2026-03-26T00:00:00+09:00", "openPrice": today, "highPrice": today, "lowPrice": today, "closePrice": today, "volume": "100", "currency": currency},
            {"timestamp": "2026-03-25T00:00:00+09:00", "openPrice": yesterday, "highPrice": yesterday, "lowPrice": yesterday, "closePrice": yesterday, "volume": "3521000", "currency": currency},
            {"timestamp": "2026-03-24T00:00:00+09:00", "openPrice": before, "highPrice": before, "lowPrice": before, "closePrice": before, "volume": "2984000", "currency": currency}
        ], "nextBefore": null}})
    }

    fn masked_name() -> String {
        format!("합성 {ACCOUNT_PLAIN} 둘")
    }

    fn listing_kr() -> Value {
        json!({"result": [
            {"symbol": "005930", "name": "합성 하나", "securityType": "STOCK", "isCommonShare": true, "isinCode": "KR7005930003"},
            {"symbol": "069500", "name": masked_name(), "securityType": "ETF", "isCommonShare": false, "isinCode": "KR7069500007"}
        ]})
    }

    fn detail_kr() -> Value {
        json!({"result": [
            {"symbol": "069500", "name": masked_name(), "englishName": "Second", "isinCode": "KR7069500007", "market": "KOSPI", "securityType": "ETF", "isCommonShare": false, "status": "ACTIVE", "currency": "KRW", "sharesOutstanding": "72",
             "koreanMarketDetail": {"liquidationTrading": false, "nxtSupported": false, "krxTradingSuspended": false, "nxtTradingSuspended": null}},
            {"symbol": "005930", "name": "합성 하나", "englishName": "First", "isinCode": "KR7005930003", "market": "KOSPI", "securityType": "STOCK", "isCommonShare": true, "status": "ACTIVE", "currency": "KRW", "sharesOutstanding": "91",
             "koreanMarketDetail": {"liquidationTrading": false, "nxtSupported": true, "krxTradingSuspended": false, "nxtTradingSuspended": false}}
        ]})
    }

    fn listing_us() -> Value {
        json!({"result": [
            {"symbol": "AAPL", "name": "Apple Inc.", "securityType": "STOCK", "isCommonShare": true, "isinCode": "US0378331005"}
        ]})
    }

    fn detail_us() -> Value {
        json!({"result": [
            {"symbol": "AAPL", "name": "Apple Inc.", "englishName": "Apple", "isinCode": "US0378331005", "market": "NASDAQ", "securityType": "STOCK", "isCommonShare": true, "status": "ACTIVE", "currency": "USD", "sharesOutstanding": "100"}
        ]})
    }

    fn session(date: &str, next: &str) -> Value {
        json!({"date": date, "integrated": {
            "preMarket": {"startTime": format!("{date}T08:00:00+09:00"), "singlePriceAuctionStartTime": format!("{date}T08:50:00+09:00"), "endTime": format!("{date}T09:00:00+09:00")},
            "regularMarket": {"startTime": format!("{date}T09:00:00+09:00"), "singlePriceAuctionStartTime": format!("{date}T15:20:00+09:00"), "endTime": format!("{date}T15:30:00+09:00")},
            "afterMarket": {"startTime": format!("{date}T15:30:00+09:00"), "singlePriceAuctionEndTime": format!("{date}T15:40:00+09:00"), "endTime": format!("{date}T20:00:00+09:00")}
        }, "unused": next})
    }

    fn calendar_kr() -> Value {
        let mut today = session("2026-03-26", "");
        let mut previous = session("2026-03-25", "");
        let mut next = session("2026-03-27", "");
        for value in [&mut today, &mut previous, &mut next] {
            value.as_object_mut().expect("object").remove("unused");
        }
        json!({"result": {"today": today, "previousBusinessDay": previous, "nextBusinessDay": next}})
    }

    fn us_day(date: &str, next: &str) -> Value {
        json!({"date": date,
            "dayMarket": {"startTime": format!("{date}T09:00:00+09:00"), "endTime": format!("{date}T16:50:00+09:00")},
            "preMarket": {"startTime": format!("{date}T17:00:00+09:00"), "endTime": format!("{date}T22:30:00+09:00")},
            "regularMarket": {"startTime": format!("{date}T22:30:00+09:00"), "endTime": format!("{next}T05:00:00+09:00")},
            "afterMarket": {"startTime": format!("{next}T05:00:00+09:00"), "endTime": format!("{next}T07:00:00+09:00")}})
    }

    fn calendar_us() -> Value {
        json!({"result": {
            "today": us_day("2026-03-26", "2026-03-27"),
            "previousBusinessDay": us_day("2026-03-25", "2026-03-26"),
            "nextBusinessDay": us_day("2026-03-27", "2026-03-28")
        }})
    }

    fn route_account(fake: &FakeToss) {
        fake.route(
            "POST",
            "/oauth2/token",
            None,
            ok(&json!({"access_token": ACCESS_TOKEN, "token_type": "Bearer", "expires_in": 3600_u32})),
        );
        fake.route("GET", "/api/v1/accounts", None, ok(&accounts()));
        fake.route("GET", "/api/v1/holdings", None, ok(&holdings()));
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
            ok(&json!({"result": {"currency": "USD", "cashBuyingPower": "3500.525"}})),
        );
        fake.route("GET", "/api/v1/transactions", None, ok(&transactions()));
    }

    fn route_market(fake: &FakeToss) {
        fake.route(
            "GET",
            "/api/v1/candles",
            None,
            ok(&candles("KRW", ["72500", "72000", "71600"])),
        );
        fake.route(
            "GET",
            "/api/v1/candles",
            Some("symbol=AAPL"),
            ok(&candles("USD", ["180.5", "178.5", "177.25"])),
        );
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
            ok(&listing_kr()),
        );
        fake.route(
            "GET",
            "/api/v1/stocks/all",
            Some("market=NASDAQ"),
            ok(&listing_us()),
        );
        fake.route("GET", "/api/v1/stocks", None, ok(&detail_kr()));
        fake.route(
            "GET",
            "/api/v1/stocks",
            Some("symbols=AAPL"),
            ok(&detail_us()),
        );
        fake.route(
            "GET",
            "/api/v1/market-calendar/KR",
            None,
            ok(&calendar_kr()),
        );
        fake.route(
            "GET",
            "/api/v1/market-calendar/US",
            None,
            ok(&calendar_us()),
        );
    }

    fn setup(name: &str) -> Setup {
        let fake = FakeToss::start().expect("fake toss");
        route_account(&fake);
        route_market(&fake);
        let scratch = Scratch::new(name);
        std::fs::create_dir_all(scratch.0.join("home/Library/Application Support"))
            .expect("application support");
        Setup { fake, scratch }
    }

    impl Setup {
        fn home(&self) -> PathBuf {
            self.scratch.0.join("home")
        }

        fn out_dir(&self) -> PathBuf {
            self.scratch.0.join("out")
        }

        fn lock_path(&self) -> PathBuf {
            default_lock_path(&self.home())
        }

        fn run_with(&self, env: &Env, words: &[&str]) -> Outcome {
            let platform = Platform {
                port: self.fake.port(),
                home: self.home(),
                time: Arc::new(VirtualTime::default()),
            };
            let arguments: Vec<CliArgument> = words
                .iter()
                .map(|word| CliArgument::new(OsString::from(*word)))
                .collect();
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let exit =
                stock_collect::run_with(&arguments, (env, &platform), &mut stdout, &mut stderr);
            Outcome {
                exit,
                stdout: String::from_utf8(stdout).expect("stdout"),
                stderr: String::from_utf8(stderr).expect("stderr"),
            }
        }

        fn run(&self) -> Outcome {
            let out = self.out_dir();
            let out_text = out.to_str().expect("utf8");
            self.run_with(&FULL_ENV, &["toss", "--out-dir", out_text])
        }

        fn read(&self, name: &str) -> String {
            match std::fs::read_to_string(self.out_dir().join(name)) {
                Ok(text) => text,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(error) => panic!("{error}"),
            }
        }

        fn lines(&self, name: &str) -> Vec<Value> {
            self.read(name)
                .lines()
                .map(|line| serde_json::from_str(line).expect("json line"))
                .collect()
        }
    }

    fn summary(counts: [(usize, usize, &str); 6]) -> String {
        let names = [
            "보유 종목",
            "계좌",
            "거래 내역",
            "일봉",
            "종목 마스터",
            "시장 달력",
        ];
        let mut text = String::new();
        for (name, (added, skipped, failure)) in names.iter().zip(counts) {
            writeln!(
                text,
                "{name}: 새 항목 {added}, 건너뜀 {skipped}, 실패 {failure}"
            )
            .expect("text");
        }
        text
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

    fn every_artifact(setup: &Setup, outcome: &Outcome) -> Vec<(String, String)> {
        let mut found = vec![
            ("stdout".to_owned(), outcome.stdout.clone()),
            ("stderr".to_owned(), outcome.stderr.clone()),
        ];
        for path in files_under(setup.out_dir())
            .into_iter()
            .chain(files_under(setup.home()))
        {
            let bytes = std::fs::read(&path).expect("artifact");
            found.push((
                path.display().to_string(),
                String::from_utf8_lossy(&bytes).into_owned(),
            ));
        }
        found
    }

    fn assert_absent(setup: &Setup, outcome: &Outcome, needles: &[&str]) {
        let artifacts = every_artifact(setup, outcome);
        assert!(artifacts.len() >= 10, "{}", artifacts.len());
        for (name, text) in &artifacts {
            for needle in needles {
                assert!(!text.contains(needle), "{needle} leaked into {name}");
            }
        }
    }

    fn keyed(values: &[Value], fields: &[&str]) -> BTreeSet<String> {
        values
            .iter()
            .map(|value| {
                fields
                    .iter()
                    .map(|field| value[*field].as_str().expect("field").to_owned())
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect()
    }

    #[test]
    fn toss_command_parses_out_dir_only() {
        let words = |list: &[&str]| -> Vec<CliArgument> {
            list.iter()
                .map(|word| CliArgument::new(OsString::from(*word)))
                .collect()
        };
        assert_eq!(
            parse_args(&words(&["toss"])),
            Ok(Command::Toss(TossOptions { out_dir: None }))
        );
        assert_eq!(
            parse_args(&words(&["toss", "--out-dir", "/data/x"])),
            Ok(Command::Toss(TossOptions {
                out_dir: Some(PathBuf::from("/data/x"))
            }))
        );
        assert_eq!(
            parse_args(&words(&["toss", "--out-dir=/data/y"])),
            Ok(Command::Toss(TossOptions {
                out_dir: Some(PathBuf::from("/data/y"))
            }))
        );
        assert_eq!(parse_args(&words(&["toss", "--help"])), Ok(Command::Usage));
        assert_eq!(
            parse_args(&words(&["toss", "--out-dir"])),
            Err(CliError::MissingValue)
        );
        assert_eq!(
            parse_args(&words(&["toss", "--out-dir", "a", "--out-dir", "b"])),
            Err(CliError::DuplicateOption)
        );
        assert_eq!(
            parse_args(&words(&["toss", "--verbose", "x"])),
            Err(CliError::UnknownOption)
        );
        assert_eq!(
            parse_args(&words(&["toss", "extra", "x"])),
            Err(CliError::UnexpectedArgument)
        );
        assert_eq!(
            parse_args(&words(&["toss", "--client-secret", "x"])),
            Err(CliError::ForbiddenSecretOption)
        );
    }

    #[test]
    fn lock_path_is_the_toss_smoke_token_lock() {
        assert_eq!(
            default_lock_path(Path::new("/Users/someone")),
            PathBuf::from(
                "/Users/someone/Library/Application Support/dev.stockcopilot.desktop/toss-token.lock"
            )
        );
        assert_eq!(
            [
                DESKTOP_RUNNING_CONTENT,
                DESKTOP_STOPPED_CONTENT,
                SMOKE_RUNNING_CONTENT,
                SMOKE_STOPPED_CONTENT
            ],
            [
                "version=1\nowner=desktop-app\nstate=running\n",
                "version=1\nowner=desktop-app\nstate=stopped\n",
                "version=1\nowner=toss-smoke\nstate=running\n",
                "version=1\nowner=toss-smoke\nstate=stopped\n",
            ]
        );
        assert_eq!(
            default_out_dir(Path::new("/Users/someone")),
            PathBuf::from("/Users/someone/.local/state/stock-collect/toss")
        );
    }

    #[test]
    fn collects_all_six_sources_into_notion_ready_files() {
        let setup = setup("all");
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stderr);
        assert_eq!(
            outcome.stdout,
            summary([
                (3, 0, "없음"),
                (1, 0, "없음"),
                (4, 1, "없음"),
                (6, 0, "없음"),
                (3, 0, "없음"),
                (6, 0, "없음"),
            ])
        );
        assert_eq!(outcome.stderr, "");
        for name in SOURCE_FILES {
            assert!(!setup.read(name).is_empty(), "{name}");
        }
        let notion_input: String = [
            "current_holdings.jsonl",
            "holding_snapshot.jsonl",
            "transaction.jsonl",
            "daily_price.jsonl",
        ]
        .iter()
        .map(|name| setup.read(name))
        .collect();
        let batch = parse_jsonl(&notion_input).expect("notion-load accepts every record");
        assert_eq!(batch.as_records().len(), 1 + 3 + 4 + 6);
    }

    #[test]
    fn holdings_and_account_keep_raw_values_without_krw_guesses() {
        let setup = setup("holdings");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let current = setup.lines("current_holdings.jsonl");
        assert_eq!(current.len(), 1);
        assert_eq!(current[0]["account"], "계좌 1");
        assert_eq!(current[0]["as_of"], "2026-03-26T10:00:00+09:00");
        let held = current[0]["holdings"].as_array().expect("holdings");
        assert_eq!(held.len(), 3);
        assert_eq!(held[0]["symbol"], "005930");
        assert_eq!(held[0]["name"], "삼성전자");
        assert_eq!(held[0]["market_value_krw"], "7200000");
        assert_eq!(held[0]["pnl_krw"], "700000");
        assert_eq!(held[1]["symbol"], "000660");
        assert_eq!(held[1]["name"], "000660");
        assert_eq!(held[2]["symbol"], "AAPL");
        assert_eq!(held[2]["current_price"], "178.5");
        for field in [
            "market_value_krw",
            "cost_krw",
            "pnl_krw",
            "weight",
            "return_rate",
        ] {
            assert!(held[2].get(field).is_none(), "{field}");
        }

        let snapshots = setup.lines("holding_snapshot.jsonl");
        assert_eq!(snapshots.len(), 3);
        assert!(snapshots.iter().all(|line| line["date"] == "2026-03-26"));

        let account = setup.lines("account.jsonl");
        assert_eq!(account.len(), 1);
        assert_eq!(account[0]["account"], "계좌 1");
        assert_eq!(account[0]["cash_buying_power_krw"], "5000000");
        assert_eq!(account[0]["cash_buying_power_usd"], "3500.525");
        assert_eq!(account[0]["valuation_krw"], "8100000");
        assert_eq!(account[0]["valuation_usd"], "1785");
    }

    #[test]
    fn trades_prices_master_and_calendar_hold_expected_rows() {
        let setup = setup("rows");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let trades = setup.lines("transaction.jsonl");
        assert_eq!(trades.len(), 4);
        let sell = trades
            .iter()
            .find(|line| line["side"] == "sell")
            .expect("sell");
        assert_eq!(sell["executed_at"], "2026-03-19T10:15:00+09:00");
        assert_eq!(sell["fee_tax"], "2840");
        assert_eq!(sell["amount"], "710000");
        assert_eq!(sell["currency"], "KRW");
        let ids: BTreeSet<&str> = trades
            .iter()
            .map(|line| line["execution_id"].as_str().expect("id"))
            .collect();
        assert_eq!(ids.len(), 4);

        let prices = setup.lines("daily_price.jsonl");
        assert_eq!(
            keyed(&prices, &["date", "symbol"]),
            [
                "2026-03-24|000660",
                "2026-03-24|005930",
                "2026-03-24|AAPL",
                "2026-03-25|000660",
                "2026-03-25|005930",
                "2026-03-25|AAPL",
            ]
            .into_iter()
            .map(String::from)
            .collect()
        );

        let instruments = setup.lines("instrument.jsonl");
        assert_eq!(
            keyed(&instruments, &["market", "symbol", "name"]),
            [
                "KR|005930|합성 하나",
                "KR|069500|069500",
                "US|AAPL|Apple Inc."
            ]
            .into_iter()
            .map(String::from)
            .collect()
        );

        let calendar = setup.lines("market_calendar.jsonl");
        assert_eq!(
            keyed(&calendar, &["market", "date"]).len(),
            6,
            "{calendar:?}"
        );
    }

    #[test]
    fn rerun_adds_no_transactions_or_daily_prices() {
        let setup = setup("rerun");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let before: Vec<String> = SOURCE_FILES.iter().map(|name| setup.read(name)).collect();
        let again = setup.run();
        assert_eq!(again.exit, CollectExit::Success, "{}", again.stderr);
        assert_eq!(
            again.stdout,
            summary([
                (0, 3, "없음"),
                (0, 1, "없음"),
                (0, 5, "없음"),
                (0, 6, "없음"),
                (0, 3, "없음"),
                (0, 6, "없음"),
            ])
        );
        for (name, previous) in SOURCE_FILES.iter().zip(&before) {
            if ["current_holdings.jsonl", "account.jsonl"].contains(name) {
                continue;
            }
            assert_eq!(&setup.read(name), previous, "{name}");
        }
    }

    #[test]
    fn broken_or_missing_state_is_rebuilt_without_duplicates() {
        let setup = setup("state");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let trades = setup.read("transaction.jsonl");
        let prices = setup.read("daily_price.jsonl");
        let state = setup.out_dir().join("state.json");

        std::fs::write(&state, "{ not json").expect("corrupt state");
        let corrupted = setup.run();
        assert_eq!(corrupted.exit, CollectExit::Success);
        assert!(corrupted.stdout.contains("거래 내역: 새 항목 0, 건너뜀 5"));
        assert!(corrupted.stdout.contains("일봉: 새 항목 0, 건너뜀 6"));
        assert_eq!(setup.read("transaction.jsonl"), trades);
        assert_eq!(setup.read("daily_price.jsonl"), prices);

        std::fs::remove_file(&state).expect("remove state");
        let mut torn = trades.clone();
        torn.push_str(trades.lines().next().expect("first"));
        torn.push('\n');
        torn.push_str("{\"kind\":\"transaction\",\"execution_id\":\"to");
        std::fs::write(setup.out_dir().join("transaction.jsonl"), torn).expect("torn");
        let missing = setup.run();
        assert_eq!(missing.exit, CollectExit::Success);
        assert!(missing.stdout.contains("거래 내역: 새 항목 0, 건너뜀 5"));
        assert_eq!(setup.read("transaction.jsonl"), trades);
        assert_eq!(setup.read("daily_price.jsonl"), prices);

        std::fs::write(setup.out_dir().join("transaction.jsonl"), "").expect("empty");
        let emptied = setup.run();
        assert!(emptied.stdout.contains("거래 내역: 새 항목 4, 건너뜀 1"));
        assert_eq!(setup.lines("transaction.jsonl").len(), 4);
    }

    #[test]
    fn only_get_requests_reach_toss_except_token_issue() {
        let setup = setup("verbs");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let requests = setup.fake.requests();
        let token: Vec<_> = requests
            .iter()
            .filter(|seen| seen.verb != "GET")
            .map(|seen| (seen.verb.clone(), seen.path().to_owned()))
            .collect();
        assert_eq!(token, [("POST".to_owned(), "/oauth2/token".to_owned())]);
        let allowed = [
            "/api/v1/accounts",
            "/api/v1/holdings",
            "/api/v1/buying-power",
            "/api/v1/transactions",
            "/api/v1/candles",
            "/api/v1/stocks/all",
            "/api/v1/stocks",
            "/api/v1/market-calendar/KR",
            "/api/v1/market-calendar/US",
        ];
        let paths: BTreeSet<&str> = requests
            .iter()
            .filter(|seen| seen.verb == "GET")
            .map(FakeTossRequest::path)
            .collect();
        assert_eq!(paths, allowed.into_iter().collect());
        assert!(
            requests
                .iter()
                .filter(|seen| seen.verb == "GET")
                .all(|seen| seen.authorization.as_deref()
                    == Some(format!("Bearer {ACCESS_TOKEN}").as_str()))
        );
    }

    #[test]
    fn account_numbers_tokens_and_keys_never_leave_memory() {
        let setup = setup("secrets");
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success);
        let holdings_calls: Vec<_> = setup
            .fake
            .requests()
            .into_iter()
            .filter(|seen| seen.path() == "/api/v1/holdings")
            .collect();
        assert_eq!(holdings_calls.len(), 1);
        assert_eq!(holdings_calls[0].account.as_deref(), Some("413"));
        assert_absent(
            &setup,
            &outcome,
            &[
                ACCOUNT_PLAIN,
                ACCOUNT_SEPARATED,
                OTHER_PLAIN,
                OTHER_SEPARATED,
                "65-437731",
                "437731",
                CLIENT_ID,
                CLIENT_SECRET,
                ACCESS_TOKEN,
                "MARKER",
            ],
        );
        setup.fake.route(
            "GET",
            "/api/v1/accounts",
            None,
            vec![FakeTossReply::status(
                401,
                &json!({"error": {"code": "invalid-token", "message": ACCOUNT_SEPARATED}}),
            )],
        );
        let failed = setup.run();
        assert_ne!(failed.exit, CollectExit::Success);
        assert_absent(
            &setup,
            &failed,
            &[
                ACCOUNT_PLAIN,
                ACCOUNT_SEPARATED,
                CLIENT_SECRET,
                ACCESS_TOKEN,
            ],
        );
    }

    #[test]
    fn missing_toss_keys_exit_five_without_network() {
        for env in [
            Env {
                id: None,
                secret: Some(CLIENT_SECRET),
            },
            Env {
                id: Some(CLIENT_ID),
                secret: None,
            },
            Env {
                id: Some("  "),
                secret: Some(CLIENT_SECRET),
            },
        ] {
            let setup = setup("keys");
            let out = setup.out_dir();
            let outcome = setup.run_with(&env, &["toss", "--out-dir", out.to_str().expect("utf8")]);
            assert_eq!(outcome.exit, CollectExit::TossKeysMissing);
            assert_eq!(outcome.exit.status().as_u8(), 5);
            assert_eq!(outcome.stdout, "");
            assert!(outcome.stderr.contains("STOCK_COLLECT_TOSS_CLIENT_ID"));
            assert!(outcome.stderr.contains("STOCK_COLLECT_TOSS_CLIENT_SECRET"));
            assert!(!outcome.stderr.contains(CLIENT_SECRET));
            assert!(!outcome.stderr.contains(CLIENT_ID));
            assert_eq!(setup.fake.requests(), Vec::new());
            assert!(!setup.lock_path().exists());
            assert!(!out.exists());
        }
    }

    fn assert_busy(setup: &Setup) {
        let holder = File::options()
            .read(true)
            .write(true)
            .open(setup.lock_path())
            .expect("open");
        holder.try_lock().expect("hold lock");
        let busy = setup.run();
        assert_eq!(busy.exit, CollectExit::TossLockUnavailable);
        assert_eq!(busy.stdout, "");
        assert!(busy.stderr.contains("toss-smoke"));
        assert_eq!(setup.fake.requests(), Vec::new());
    }

    #[test]
    fn held_lock_or_running_marker_stops_before_any_request() {
        let setup = setup("lock");
        let parent = setup.lock_path().parent().expect("parent").to_path_buf();
        std::fs::create_dir_all(&parent).expect("parent");
        std::fs::write(setup.lock_path(), SMOKE_STOPPED_CONTENT).expect("marker");
        assert_busy(&setup);

        for marker in [
            DESKTOP_RUNNING_CONTENT,
            SMOKE_RUNNING_CONTENT,
            "",
            "garbage",
        ] {
            std::fs::write(setup.lock_path(), marker).expect("marker");
            let refused = setup.run();
            assert_eq!(refused.exit, CollectExit::TossLockUnavailable, "{marker:?}");
            assert_eq!(setup.fake.requests(), Vec::new(), "{marker:?}");
            assert_eq!(
                std::fs::read_to_string(setup.lock_path()).expect("lock"),
                marker
            );
        }

        for marker in [DESKTOP_STOPPED_CONTENT, SMOKE_STOPPED_CONTENT] {
            std::fs::write(setup.lock_path(), marker).expect("marker");
            assert_eq!(setup.run().exit, CollectExit::Success, "{marker:?}");
            assert_eq!(
                std::fs::read_to_string(setup.lock_path()).expect("lock"),
                marker
            );
        }
    }

    #[test]
    fn missing_lock_file_is_created_as_a_stopped_marker() {
        let setup = setup("fresh-lock");
        assert!(!setup.lock_path().exists());
        assert_eq!(setup.run().exit, CollectExit::Success);
        assert_eq!(
            std::fs::read_to_string(setup.lock_path()).expect("lock"),
            SMOKE_STOPPED_CONTENT
        );
    }

    #[test]
    fn rate_limited_reads_are_retried_without_duplicate_trades() {
        let setup = setup("limit");
        setup.fake.route(
            "GET",
            "/api/v1/transactions",
            None,
            vec![
                FakeTossReply::limited(1),
                FakeTossReply::limited(2),
                FakeTossReply::ok(&transactions()),
            ],
        );
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        let calls = setup
            .fake
            .requests()
            .iter()
            .filter(|seen| seen.path() == "/api/v1/transactions")
            .count();
        assert_eq!(calls, 3);
        assert_eq!(setup.lines("transaction.jsonl").len(), 4);
        assert!(
            outcome
                .stdout
                .contains("거래 내역: 새 항목 4, 건너뜀 1, 실패 없음")
        );
        let again = setup.run();
        assert!(
            again
                .stdout
                .contains("거래 내역: 새 항목 0, 건너뜀 5, 실패 없음")
        );
        assert_eq!(setup.lines("transaction.jsonl").len(), 4);
    }

    #[test]
    fn persistent_rate_limit_is_reported_as_a_failure_class() {
        let setup = setup("limit-hard");
        setup.fake.route(
            "GET",
            "/api/v1/transactions",
            None,
            vec![FakeTossReply::limited(1)],
        );
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert!(
            outcome
                .stdout
                .contains("거래 내역: 새 항목 0, 건너뜀 0, 실패 요청 한도"),
            "{}",
            outcome.stdout
        );
        assert_eq!(setup.read("transaction.jsonl"), "");
        assert_eq!(setup.lines("daily_price.jsonl").len(), 6);
    }

    #[test]
    fn partial_failure_keeps_other_sources_and_exits_nine() {
        let setup = setup("partial");
        setup.fake.route(
            "GET",
            "/api/v1/market-calendar/US",
            None,
            vec![FakeTossReply::status(
                500,
                &json!({"error": {"code": "internal-server-error"}}),
            )],
        );
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(outcome.exit.status().as_u8(), 9);
        assert_eq!(
            outcome.stdout,
            summary([
                (3, 0, "없음"),
                (1, 0, "없음"),
                (4, 1, "없음"),
                (6, 0, "없음"),
                (3, 0, "없음"),
                (3, 0, "서버 오류"),
            ])
        );
        assert_eq!(setup.lines("transaction.jsonl").len(), 4);
        assert_eq!(setup.lines("market_calendar.jsonl").len(), 3);
    }

    #[test]
    fn rejected_credentials_fail_every_source_without_values() {
        let setup = setup("denied");
        setup.fake.route(
            "POST",
            "/oauth2/token",
            None,
            vec![FakeTossReply::status(
                401,
                &json!({"error": "invalid_client", "error_description": CLIENT_SECRET}),
            )],
        );
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::TossFailed);
        assert_eq!(outcome.stdout.lines().count(), 6);
        assert!(
            outcome
                .stdout
                .lines()
                .all(|line| line.contains("새 항목 0") && !line.contains("실패 없음")),
            "{}",
            outcome.stdout
        );
        assert!(
            outcome
                .stdout
                .starts_with("보유 종목: 새 항목 0, 건너뜀 0, 실패 인증 거부")
        );
        assert!(!outcome.stdout.contains(CLIENT_SECRET));
        assert!(setup.fake.requests().iter().all(|seen| seen.verb == "POST"));
    }

    #[test]
    fn default_out_dir_is_under_the_home_folder() {
        let setup = setup("default");
        let outcome = setup.run_with(&FULL_ENV, &["toss"]);
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stderr);
        let folder = default_out_dir(&setup.home());
        assert!(folder.join("transaction.jsonl").is_file());
        assert!(folder.join("state.json").is_file());
    }
}
