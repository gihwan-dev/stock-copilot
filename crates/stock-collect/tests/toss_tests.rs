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
        APP_DATA_DIR_NAME, AppStopConfirmation, DESKTOP_RUNNING_CONTENT, DESKTOP_STOPPED_CONTENT,
        LOCK_FILE_NAME, SMOKE_RUNNING_CONTENT, SMOKE_STOPPED_CONTENT, acquire, default_lock_path,
    };
    use testkit::{FakeToss, FakeTossReply, FakeTossRequest};

    const CLIENT_ID: &str = "cid-qzxMARKERid-4417";
    const CLIENT_SECRET: &str = "csec-hgfMARKERsecret-9921";
    const ACCESS_TOKEN: &str = "tok-wvuMARKERaccess-5530";
    const ACCOUNT_PLAIN: &str = "98765437731";
    const ACCOUNT_SEPARATED: &str = "987-65-437731";
    const OTHER_PLAIN: &str = "55501234568";
    const OTHER_SEPARATED: &str = "555-01-234568";
    const BASE_SECONDS: i64 = 1_774_508_400;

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
        offset: AtomicI64,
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
        settlement: [&str; 2],
    ) -> Value {
        let [settled, processed] = settlement;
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
               "settlementDate": settled, "settled": true, "transactionTime": processed, "isCancellation": false,
               "accountNo": ACCOUNT_PLAIN})
    }

    fn transactions() -> Value {
        let pending = json!({"transactionType": "BUY", "marketCountry": "US", "currency": "USD", "symbol": "AAPL",
            "assetClass": "STOCK", "isinCode": "US0378331005", "quantity": "3", "filledPrice": null, "amount": "567.36",
            "commission": "0.57", "tax": "0", "netAmount": "567.93", "exchangeRate": null,
            "settlementDate": "2026-03-27", "settled": false, "transactionTime": null, "isCancellation": false});
        json!({"result": {"transactions": [
            pending,
            trade("BUY", "US", "AAPL", ["3", "189.12", "567.36", "0.57", "0"], ["2026-03-20", "2026-03-20T05:40:00+09:00"]),
            trade("SELL", "KR", "005930", ["10", "71000", "710000", "1420", "1420"], ["2026-03-19", "2026-03-19T06:10:00+09:00"]),
            trade("BUY", "KR", "005930", ["1", "70000", "70000", "140", "0"], ["2026-03-18", "2026-03-18T06:10:00+09:00"]),
            trade("BUY", "KR", "005930", ["1", "70000", "70000", "140", "0"], ["2026-03-18", "2026-03-18T06:10:00+09:00"])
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
        fake.route(
            "GET",
            "/api/v1/exchange-rate",
            None,
            ok(&json!({"result": {"baseCurrency": "USD", "quoteCurrency": "KRW", "rate": "1351", "midRate": "1350.5",
                "basisPoint": "0", "rateChangeType": "UP",
                "validFrom": "2026-03-25T16:00:00+09:00", "validUntil": "2026-03-26T16:00:00+09:00"}})),
        );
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
        Setup {
            fake,
            scratch,
            offset: AtomicI64::new(0),
        }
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

        fn shift_hours(&self, hours: i64) {
            self.offset
                .store(hours.checked_mul(3_600).expect("hours"), Ordering::SeqCst);
        }

        fn run_with(&self, env: &Env, words: &[&str]) -> Outcome {
            let platform = Platform {
                port: self.fake.port(),
                home: self.home(),
                time: Arc::new(VirtualTime(AtomicI64::new(
                    self.offset
                        .load(Ordering::SeqCst)
                        .checked_mul(1_000_000_000)
                        .expect("offset"),
                ))),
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
            self.run_with(&FULL_ENV, &["toss", "--out-dir", out_text, "--app-stopped"])
        }

        fn run_unconfirmed(&self) -> Outcome {
            let out = self.out_dir();
            let out_text = out.to_str().expect("utf8");
            self.run_with(&FULL_ENV, &["toss", "--out-dir", out_text])
        }

        fn lock_text(&self) -> String {
            std::fs::read_to_string(self.lock_path()).expect("lock")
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

    fn noted(text: &str, label: &str, note: &str) -> String {
        let mut joined = String::new();
        for line in text.lines() {
            if line.starts_with(&format!("{label}: ")) {
                joined.push_str(&line.replacen(", 실패 ", &format!(", {note}, 실패 "), 1));
            } else {
                joined.push_str(line);
            }
            joined.push('\n');
        }
        joined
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
            Ok(Command::Toss(TossOptions {
                out_dir: None,
                app_stopped: AppStopConfirmation::NotProvided
            }))
        );
        assert_eq!(
            parse_args(&words(&["toss", "--out-dir", "/data/x"])),
            Ok(Command::Toss(TossOptions {
                out_dir: Some(PathBuf::from("/data/x")),
                app_stopped: AppStopConfirmation::NotProvided
            }))
        );
        assert_eq!(
            parse_args(&words(&["toss", "--app-stopped", "--out-dir=/data/y"])),
            Ok(Command::Toss(TossOptions {
                out_dir: Some(PathBuf::from("/data/y")),
                app_stopped: AppStopConfirmation::Confirmed
            }))
        );
        assert_eq!(
            parse_args(&words(&["toss", "--app-stopped", "--app-stopped"])),
            Err(CliError::DuplicateOption)
        );
        assert_eq!(
            parse_args(&words(&["toss", "--app-stopped=yes"])),
            Err(CliError::UnknownOption)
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
                APP_DATA_DIR_NAME,
                LOCK_FILE_NAME,
                DESKTOP_RUNNING_CONTENT,
                DESKTOP_STOPPED_CONTENT,
                SMOKE_RUNNING_CONTENT,
                SMOKE_STOPPED_CONTENT
            ],
            [
                toss_smoke::lock::APP_DATA_DIR_NAME,
                toss_smoke::lock::LOCK_FILE_NAME,
                toss_smoke::lock::DESKTOP_RUNNING_CONTENT,
                toss_smoke::lock::DESKTOP_STOPPED_CONTENT,
                toss_smoke::lock::SMOKE_RUNNING_CONTENT,
                toss_smoke::lock::SMOKE_STOPPED_CONTENT,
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
            noted(
                &summary([
                    (2, 0, "없음"),
                    (1, 0, "없음"),
                    (4, 1, "없음"),
                    (6, 0, "없음"),
                    (3, 0, "없음"),
                    (6, 0, "없음"),
                ]),
                "보유 종목",
                "장 마감 전 1"
            )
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
        assert_eq!(batch.as_records().len(), 1 + 2 + 4 + 6);
    }

    #[test]
    fn holdings_and_account_keep_raw_values_without_krw_guesses() {
        let setup = setup("holdings");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let current = setup.lines("current_holdings.jsonl");
        assert_eq!(current.len(), 1);
        assert_eq!(current[0]["account"], "계좌 1");
        assert_eq!(current[0]["as_of"], "2026-03-26T16:00:00+09:00");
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
        for (field, expected) in [
            ("market_value_krw", "2410643"),
            ("cost_krw", "2097327"),
            ("pnl_krw", "313316"),
            ("weight", "11.91"),
            ("return_rate", "14.94"),
        ] {
            assert_eq!(held[2][field], expected, "{field} {}", held[2]);
        }

        let snapshots = setup.lines("holding_snapshot.jsonl");
        assert_eq!(snapshots.len(), 2);
        assert_eq!(
            snapshots
                .iter()
                .map(|line| format!(
                    "{}|{}",
                    line["date"].as_str().expect("date"),
                    line["holding"]["symbol"].as_str().expect("symbol")
                ))
                .collect::<BTreeSet<String>>(),
            ["2026-03-26|005930", "2026-03-26|000660"]
                .into_iter()
                .map(String::from)
                .collect()
        );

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
        assert_eq!(sell["processed_at"], "2026-03-19T06:10:00+09:00");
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
    fn trade_times_are_settlement_processing_times_not_execution_times() {
        let setup = setup("processed-at");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let trades = setup.lines("transaction.jsonl");
        let (traded_on, settled_on) = ("2026-03-17", "2026-03-19");
        let sell = trades
            .iter()
            .find(|line| line["side"] == "sell")
            .expect("sell");
        let processed_at = sell["processed_at"].as_str().expect("processed");
        assert!(processed_at.starts_with(settled_on), "{processed_at}");
        assert!(!processed_at.starts_with(traded_on), "{processed_at}");
        assert_eq!(
            keyed(&trades, &["symbol", "side", "processed_at"]),
            [
                "AAPL|buy|2026-03-20T05:40:00+09:00",
                "005930|sell|2026-03-19T06:10:00+09:00",
                "005930|buy|2026-03-18T06:10:00+09:00",
            ]
            .into_iter()
            .map(String::from)
            .collect()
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
            noted(
                &summary([
                    (0, 2, "없음"),
                    (0, 1, "없음"),
                    (0, 5, "없음"),
                    (0, 6, "없음"),
                    (0, 3, "없음"),
                    (0, 6, "없음"),
                ]),
                "보유 종목",
                "장 마감 전 1"
            )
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
            "/api/v1/exchange-rate",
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

    fn assert_refused(setup: &Setup, refused: &Outcome, hint: &str) {
        assert_eq!(refused.exit, CollectExit::TossLockUnavailable);
        assert_eq!(refused.exit.status().as_u8(), 12);
        assert_eq!(refused.stdout, "");
        assert_eq!(refused.stderr.lines().count(), 1, "{}", refused.stderr);
        assert!(refused.stderr.contains(hint), "{}", refused.stderr);
        assert_eq!(setup.fake.requests(), Vec::new());
    }

    fn assert_busy(setup: &Setup) {
        let holder = File::options()
            .read(true)
            .write(true)
            .open(setup.lock_path())
            .expect("open");
        holder.try_lock().expect("hold lock");
        assert_refused(setup, &setup.run(), "toss-smoke");
        assert_refused(setup, &setup.run_unconfirmed(), "toss-smoke");
    }

    fn write_marker(setup: &Setup, marker: &str) {
        let parent = setup.lock_path().parent().expect("parent").to_path_buf();
        std::fs::create_dir_all(&parent).expect("parent");
        std::fs::write(setup.lock_path(), marker).expect("marker");
    }

    #[test]
    fn held_lock_or_running_marker_stops_before_any_request() {
        let setup = setup("lock");
        for marker in [DESKTOP_STOPPED_CONTENT, SMOKE_STOPPED_CONTENT] {
            write_marker(&setup, marker);
            assert_busy(&setup);
            assert_eq!(setup.lock_text(), marker);
        }
        for (marker, hint) in [
            (DESKTOP_RUNNING_CONTENT, "잠금 파일을 지우고"),
            ("", "빈 잠금 파일이면 지우고"),
            ("garbage", "빈 잠금 파일이면 지우고"),
        ] {
            write_marker(&setup, marker);
            for refused in [setup.run(), setup.run_unconfirmed()] {
                assert_refused(&setup, &refused, hint);
                assert!(refused.stderr.contains("토스에 요청하지 않았습니다"));
                assert!(
                    !refused.stderr.contains("toss-smoke로"),
                    "{}",
                    refused.stderr
                );
            }
            assert_eq!(setup.lock_text(), marker);
        }
    }

    #[test]
    fn stale_smoke_running_marker_is_recovered_with_the_app_stopped_confirmation() {
        let setup = setup("stale-running");
        write_marker(&setup, SMOKE_RUNNING_CONTENT);
        assert_refused(&setup, &setup.run_unconfirmed(), "--app-stopped");
        assert_eq!(setup.lock_text(), SMOKE_RUNNING_CONTENT);
        let recovered = setup.run();
        assert_eq!(recovered.exit, CollectExit::Success, "{}", recovered.stderr);
        assert_eq!(setup.lock_text(), SMOKE_STOPPED_CONTENT);
    }

    #[test]
    fn existing_lock_file_and_folder_permissions_are_tightened() {
        use std::os::unix::fs::PermissionsExt as _;
        let setup = setup("lock-mode");
        write_marker(&setup, SMOKE_STOPPED_CONTENT);
        let folder = setup.lock_path().parent().expect("parent").to_path_buf();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).expect("folder");
        std::fs::set_permissions(setup.lock_path(), std::fs::Permissions::from_mode(0o644))
            .expect("file");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let mode =
            |path: &Path| std::fs::metadata(path).expect("mode").permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        assert_eq!(mode(&setup.lock_path()), 0o600);
    }

    #[test]
    fn creating_the_lock_leaves_no_empty_or_temporary_files() {
        let setup = setup("lock-create");
        let folder = setup.lock_path().parent().expect("parent").to_path_buf();
        let held = acquire(&setup.lock_path(), AppStopConfirmation::Confirmed).expect("lock");
        let names: Vec<String> = std::fs::read_dir(&folder)
            .expect("folder")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, vec![LOCK_FILE_NAME.to_owned()]);
        assert_eq!(setup.lock_text(), SMOKE_RUNNING_CONTENT);
        release(held);
        assert_eq!(setup.lock_text(), SMOKE_STOPPED_CONTENT);
    }

    #[test]
    fn only_a_desktop_stopped_marker_skips_the_app_stopped_confirmation() {
        let desktop = setup("desktop-stopped");
        write_marker(&desktop, DESKTOP_STOPPED_CONTENT);
        let proven = desktop.run_unconfirmed();
        assert_eq!(proven.exit, CollectExit::Success, "{}", proven.stderr);
        assert_eq!(desktop.lock_text(), DESKTOP_STOPPED_CONTENT);

        let other = setup("smoke-stopped");
        write_marker(&other, SMOKE_STOPPED_CONTENT);
        assert_refused(&other, &other.run_unconfirmed(), "--app-stopped");
        assert_eq!(other.lock_text(), SMOKE_STOPPED_CONTENT);
        let confirmed = other.run();
        assert_eq!(confirmed.exit, CollectExit::Success, "{}", confirmed.stderr);
        assert_eq!(other.lock_text(), SMOKE_STOPPED_CONTENT);
    }

    #[test]
    fn missing_lock_file_or_folder_needs_the_app_stopped_confirmation() {
        let setup = setup("fresh-lock");
        let folder = setup.lock_path().parent().expect("parent").to_path_buf();
        assert!(!folder.exists());
        assert_refused(&setup, &setup.run_unconfirmed(), "--app-stopped");
        assert!(!folder.exists());
        let created = setup.run();
        assert_eq!(created.exit, CollectExit::Success, "{}", created.stderr);
        assert_eq!(setup.lock_text(), SMOKE_STOPPED_CONTENT);

        std::fs::remove_file(setup.lock_path()).expect("remove lock");
        setup.fake.clear_requests();
        assert_refused(&setup, &setup.run_unconfirmed(), "--app-stopped");
        assert!(!setup.lock_path().exists());
        assert_eq!(setup.run().exit, CollectExit::Success);
        assert_eq!(setup.lock_text(), SMOKE_STOPPED_CONTENT);
    }

    #[test]
    fn confirmed_lock_reads_running_until_it_is_released() {
        let smoke = setup("running-marker");
        let path = smoke.lock_path();
        assert_eq!(
            acquire(&path, AppStopConfirmation::NotProvided).map(|_held| ()),
            Err(stock_collect::toss_lock::LockRefusal::Unconfirmed)
        );
        let held = acquire(&path, AppStopConfirmation::Confirmed).expect("lock");
        assert_eq!(smoke.lock_text(), SMOKE_RUNNING_CONTENT);
        assert_eq!(
            acquire(&path, AppStopConfirmation::Confirmed).map(|_other| ()),
            Err(stock_collect::toss_lock::LockRefusal::Busy)
        );
        release(held);
        assert_eq!(smoke.lock_text(), SMOKE_STOPPED_CONTENT);
        let desktop = setup("desktop-held");
        write_marker(&desktop, DESKTOP_STOPPED_CONTENT);
        release(acquire(&desktop.lock_path(), AppStopConfirmation::NotProvided).expect("lock"));
        assert_eq!(desktop.lock_text(), DESKTOP_STOPPED_CONTENT);
    }

    fn release(_lock: stock_collect::toss_lock::TokenLock) {}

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
                (2, 0, "선행 소스 실패"),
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
        assert_eq!(setup.fake.requests().len(), 1);
        assert!(
            outcome
                .stdout
                .lines()
                .all(|line| line.ends_with("실패 인증 거부")),
            "{}",
            outcome.stdout
        );
    }

    #[test]
    fn default_out_dir_is_under_the_home_folder() {
        let setup = setup("default");
        let outcome = setup.run_with(&FULL_ENV, &["toss", "--app-stopped"]);
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stderr);
        let folder = default_out_dir(&setup.home());
        assert!(folder.join("transaction.jsonl").is_file());
        assert!(folder.join("state.json").is_file());
    }

    fn line_of<'text>(stdout: &'text str, label: &str) -> &'text str {
        stdout
            .lines()
            .find(|line| line.starts_with(&format!("{label}: ")))
            .expect("source line")
    }

    fn two_brokerage(first: i64, second: i64) -> Value {
        json!({"result": [
            {"accountNo": OTHER_PLAIN, "accountSeq": first, "accountType": "BROKERAGE"},
            {"accountNo": ACCOUNT_PLAIN, "accountSeq": second, "accountType": "BROKERAGE"}
        ]})
    }

    fn server_error() -> FakeTossReply {
        FakeTossReply::status(500, &json!({"error": {"code": "internal-server-error"}}))
    }

    #[test]
    fn rejected_holding_keeps_previous_holdings_list_and_flags_prices() {
        let setup = setup("rejected-holding");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let before = setup.read("current_holdings.jsonl");
        let mut broken = holdings();
        broken["result"]["items"][2]["averagePurchasePrice"] = json!("155.3000000000001");
        setup
            .fake
            .route("GET", "/api/v1/holdings", None, ok(&broken));
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(setup.read("current_holdings.jsonl"), before);
        assert_eq!(
            line_of(&outcome.stdout, "보유 종목"),
            "보유 종목: 새 항목 0, 건너뜀 1, 스냅샷 못 씀 2, 실패 레코드 거부"
        );
        assert!(
            line_of(&outcome.stdout, "일봉").ends_with("실패 선행 소스 실패"),
            "{}",
            outcome.stdout
        );
    }

    #[test]
    fn every_failure_class_is_reported_and_prices_flag_missing_holdings() {
        let setup = setup("two-failures");
        setup.fake.route(
            "GET",
            "/api/v1/accounts",
            None,
            ok(&two_brokerage(413, 520)),
        );
        let mut broken = holdings();
        broken["result"]["items"][2]["averagePurchasePrice"] = json!("155.3000000000001");
        setup.fake.route(
            "GET",
            "/api/v1/holdings",
            None,
            vec![FakeTossReply::ok(&broken), server_error()],
        );
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        let held = line_of(&outcome.stdout, "보유 종목");
        assert!(held.ends_with("실패 서버 오류·레코드 거부"), "{held}");
        assert!(
            line_of(&outcome.stdout, "일봉").contains("선행 소스 실패"),
            "{}",
            outcome.stdout
        );
        assert_eq!(setup.read("current_holdings.jsonl"), "");
    }

    #[test]
    fn failed_holdings_or_cash_keep_previous_account_values() {
        let setup = setup("account-keep");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let before = setup.read("account.jsonl");
        assert!(before.contains("valuation_krw"));

        setup
            .fake
            .route("GET", "/api/v1/holdings", None, vec![server_error()]);
        let held = setup.run();
        assert_eq!(held.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(setup.read("account.jsonl"), before);
        assert!(
            line_of(&held.stdout, "계좌").contains("서버 오류"),
            "{}",
            held.stdout
        );

        setup
            .fake
            .route("GET", "/api/v1/holdings", None, ok(&holdings()));
        setup.fake.route(
            "GET",
            "/api/v1/buying-power",
            Some("currency=USD"),
            vec![server_error()],
        );
        let cash = setup.run();
        assert_eq!(cash.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(setup.read("account.jsonl"), before);
        assert!(
            line_of(&cash.stdout, "계좌").contains("서버 오류"),
            "{}",
            cash.stdout
        );
    }

    #[test]
    fn unusable_values_are_failures_that_keep_previous_lines() {
        let cash = setup("negative");
        assert_eq!(cash.run().exit, CollectExit::Success);
        let before = cash.read("account.jsonl");
        cash.fake.route(
            "GET",
            "/api/v1/buying-power",
            Some("currency=KRW"),
            ok(&json!({"result": {"currency": "KRW", "cashBuyingPower": "-1000"}})),
        );
        let outcome = cash.run();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(cash.read("account.jsonl"), before);
        assert!(
            line_of(&outcome.stdout, "계좌").ends_with("실패 응답 형식"),
            "{}",
            outcome.stdout
        );

        let fresh = setup("fee-overflow");
        let mut rows = transactions();
        rows["result"]["transactions"][2]["commission"] = json!("0.1234567890123456789012345678");
        rows["result"]["transactions"][2]["tax"] = json!("1000000000");
        fresh
            .fake
            .route("GET", "/api/v1/transactions", None, ok(&rows));
        let trades = fresh.run();
        assert_eq!(trades.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(
            line_of(&trades.stdout, "거래 내역"),
            "거래 내역: 새 항목 3, 건너뜀 2, 실패 응답 형식"
        );
        assert!(
            fresh
                .lines("transaction.jsonl")
                .iter()
                .all(|line| line["side"] != "sell")
        );
    }

    #[test]
    fn masked_account_tails_in_names_fall_back_to_the_symbol() {
        let setup = setup("masked");
        let mut masked = holdings();
        masked["result"]["items"][0]["name"] = json!("메모 ***-**-437731");
        setup
            .fake
            .route("GET", "/api/v1/holdings", None, ok(&masked));
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        assert_eq!(
            setup.lines("current_holdings.jsonl")[0]["holdings"][0]["name"],
            "005930"
        );
        assert_absent(&setup, &outcome, &["437731"]);
    }

    #[test]
    fn no_brokerage_account_keeps_previous_files_and_exits_nine() {
        let setup = setup("no-account");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let holdings_before = setup.read("current_holdings.jsonl");
        let account_before = setup.read("account.jsonl");
        setup.fake.route(
            "GET",
            "/api/v1/accounts",
            None,
            ok(&json!({"result": [
                {"accountNo": OTHER_PLAIN, "accountSeq": 520_i64, "accountType": "PENSION_SAVINGS"}
            ]})),
        );
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        for label in ["보유 종목", "계좌", "거래 내역"] {
            assert!(
                line_of(&outcome.stdout, label).ends_with("실패 계좌 없음"),
                "{}",
                outcome.stdout
            );
        }
        assert_eq!(setup.read("current_holdings.jsonl"), holdings_before);
        assert_eq!(setup.read("account.jsonl"), account_before);
    }

    fn account_labels(setup: &Setup) -> BTreeSet<String> {
        setup
            .lines("account.jsonl")
            .iter()
            .map(|line| line["account"].as_str().expect("label").to_owned())
            .collect()
    }

    #[test]
    fn account_labels_survive_a_closed_account() {
        let setup = setup("labels");
        setup.fake.route(
            "GET",
            "/api/v1/accounts",
            None,
            ok(&two_brokerage(100, 413)),
        );
        assert_eq!(setup.run().exit, CollectExit::Success);
        let trades = setup.read("transaction.jsonl");
        assert_eq!(setup.lines("transaction.jsonl").len(), 8);

        setup
            .fake
            .route("GET", "/api/v1/accounts", None, ok(&accounts()));
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        assert_eq!(
            line_of(&outcome.stdout, "거래 내역"),
            "거래 내역: 새 항목 0, 건너뜀 5, 실패 없음"
        );
        assert_eq!(setup.read("transaction.jsonl"), trades);
        assert_eq!(
            account_labels(&setup),
            BTreeSet::from(["계좌 2".to_owned()])
        );

        setup
            .fake
            .route("GET", "/api/v1/accounts", None, ok(&two_brokerage(77, 413)));
        let reopened = setup.run();
        assert_eq!(reopened.exit, CollectExit::Success, "{}", reopened.stdout);
        assert_eq!(
            account_labels(&setup),
            BTreeSet::from(["계좌 2".to_owned(), "계좌 3".to_owned()])
        );
    }

    #[test]
    fn lost_account_labels_stop_account_sources_instead_of_renumbering() {
        let setup = setup("labels-lost");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let labels = setup.out_dir().join("accounts.json");
        assert!(labels.is_file());
        let before: Vec<String> = SOURCE_FILES.iter().map(|name| setup.read(name)).collect();
        for broken in [
            None,
            Some("{ not json"),
            Some("{\"version\":1,\"accounts\":[{\"seq\":413,\"number\":0}]}"),
        ] {
            match broken {
                None => std::fs::remove_file(&labels).expect("remove labels"),
                Some(text) => std::fs::write(&labels, text).expect("break labels"),
            }
            let outcome = setup.run();
            assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
            for label in ["보유 종목", "계좌", "거래 내역"] {
                assert!(
                    line_of(&outcome.stdout, label).ends_with("실패 계좌 이름표 분실"),
                    "{}",
                    outcome.stdout
                );
            }
            for (name, previous) in SOURCE_FILES.iter().zip(&before) {
                assert_eq!(&setup.read(name), previous, "{name}");
            }
        }
    }

    #[test]
    fn execution_ids_ignore_fees_settlement_digits_and_nanoseconds() {
        let setup = setup("stable-ids");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let trades = setup.read("transaction.jsonl");
        let mut revised = transactions();
        let row = &mut revised["result"]["transactions"][1];
        row["commission"] = json!("0.6");
        row["tax"] = json!("0.01");
        row["settlementDate"] = json!("2026-03-23");
        row["quantity"] = json!("3.000");
        row["filledPrice"] = json!("189.1200");
        row["transactionTime"] = json!("2026-03-20T05:40:00.250+09:00");
        setup
            .fake
            .route("GET", "/api/v1/transactions", None, ok(&revised));
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        assert_eq!(
            line_of(&outcome.stdout, "거래 내역"),
            "거래 내역: 새 항목 0, 건너뜀 5, 실패 없음"
        );
        assert_eq!(setup.read("transaction.jsonl"), trades);
    }

    fn cancelled(mut row: Value) -> Value {
        row["isCancellation"] = json!(true);
        row
    }

    #[test]
    fn cancelled_trades_inside_the_window_are_removed_and_counted() {
        let setup = setup("cancel");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let mut old = setup.lines("transaction.jsonl")[0].clone();
        old["processed_at"] = json!("2025-06-02T10:00:00+09:00");
        old["execution_id"] = json!("toss-outside-window");
        let mut file = setup.read("transaction.jsonl");
        file.push_str(&old.to_string());
        file.push('\n');
        std::fs::write(setup.out_dir().join("transaction.jsonl"), file).expect("old row");

        let original = transactions();
        let rows = original["result"]["transactions"]
            .as_array()
            .expect("rows")
            .clone();
        let revised = json!({"result": {"transactions": [
            rows[0].clone(),
            rows[1].clone(),
            cancelled(rows[2].clone()),
            rows[3].clone(),
            cancelled(rows[4].clone())
        ], "nextCursor": null, "hasNext": false}});
        setup
            .fake
            .route("GET", "/api/v1/transactions", None, ok(&revised));
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        assert_eq!(
            line_of(&outcome.stdout, "거래 내역"),
            "거래 내역: 새 항목 0, 건너뜀 5, 취소 반영 2, 실패 없음"
        );
        let kept = setup.lines("transaction.jsonl");
        assert_eq!(
            keyed(&kept, &["symbol", "side", "processed_at"]),
            [
                "AAPL|buy|2025-06-02T10:00:00+09:00",
                "AAPL|buy|2026-03-20T05:40:00+09:00",
                "005930|buy|2026-03-18T06:10:00+09:00",
            ]
            .into_iter()
            .map(String::from)
            .collect()
        );
        assert_eq!(kept.len(), 3);

        let settled = setup.read("transaction.jsonl");
        setup
            .fake
            .route("GET", "/api/v1/transactions", None, vec![server_error()]);
        let failed = setup.run();
        assert_eq!(failed.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(setup.read("transaction.jsonl"), settled);
    }

    #[test]
    fn output_folder_inside_a_git_work_tree_is_refused_before_writing() {
        let setup = setup("in-repo");
        let repo = setup.scratch.0.join("repo");
        std::fs::create_dir_all(repo.join(".git")).expect("git");
        let out = repo.join("data").join("toss");
        let outcome = setup.run_with(
            &FULL_ENV,
            &[
                "toss",
                "--out-dir",
                out.to_str().expect("utf8"),
                "--app-stopped",
            ],
        );
        assert_eq!(outcome.exit, CollectExit::ConfigInvalid);
        assert!(
            outcome.stderr.contains("git 작업 사본"),
            "{}",
            outcome.stderr
        );
        assert_eq!(outcome.stdout, "");
        assert!(!repo.join("data").exists());

        std::fs::create_dir_all(setup.home().join(".git")).expect("home git");
        let defaulted = setup.run_with(&FULL_ENV, &["toss", "--app-stopped"]);
        assert_eq!(defaulted.exit, CollectExit::ConfigInvalid);
        assert!(!default_out_dir(&setup.home()).exists());
        assert!(!setup.lock_path().exists());
        assert_eq!(setup.fake.requests(), Vec::new());
    }

    #[test]
    fn unavailable_master_entries_keep_their_previous_line() {
        let setup = setup("delisted");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let before = setup.read("instrument.jsonl");
        let mut delisted = detail_kr();
        delisted["result"][0]["status"] = json!("DELISTED");
        setup
            .fake
            .route("GET", "/api/v1/stocks", None, ok(&delisted));
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        assert_eq!(
            line_of(&outcome.stdout, "종목 마스터"),
            "종목 마스터: 새 항목 0, 건너뜀 2, 확인 못 함 1, 실패 없음"
        );
        assert_eq!(setup.read("instrument.jsonl"), before);
    }

    fn snapshot_keys(setup: &Setup) -> BTreeSet<String> {
        setup
            .lines("holding_snapshot.jsonl")
            .iter()
            .map(|line| {
                format!(
                    "{}|{}",
                    line["date"].as_str().expect("date"),
                    line["holding"]["symbol"].as_str().expect("symbol")
                )
            })
            .collect()
    }

    #[test]
    fn holding_snapshots_wait_for_each_market_close() {
        let day = setup("snapshot-close");
        day.shift_hours(-8);
        let premarket = day.run();
        assert_eq!(premarket.exit, CollectExit::Success, "{}", premarket.stdout);
        assert_eq!(
            line_of(&premarket.stdout, "보유 종목"),
            "보유 종목: 새 항목 1, 건너뜀 0, 장 마감 전 2, 실패 없음"
        );
        assert_eq!(
            snapshot_keys(&day),
            BTreeSet::from(["2026-03-25|AAPL".to_owned()])
        );
        assert_eq!(
            day.lines("current_holdings.jsonl")[0]["holdings"]
                .as_array()
                .expect("holdings")
                .len(),
            3
        );

        day.shift_hours(-6);
        let morning = day.run();
        assert_eq!(
            line_of(&morning.stdout, "보유 종목"),
            "보유 종목: 새 항목 0, 건너뜀 0, 장 마감 전 3, 실패 없음"
        );
        assert_eq!(snapshot_keys(&day).len(), 1);

        day.shift_hours(0);
        let evening = day.run();
        assert_eq!(
            line_of(&evening.stdout, "보유 종목"),
            "보유 종목: 새 항목 2, 건너뜀 0, 장 마감 전 1, 실패 없음"
        );

        day.shift_hours(15);
        let next_dawn = day.run();
        assert_eq!(
            line_of(&next_dawn.stdout, "보유 종목"),
            "보유 종목: 새 항목 1, 건너뜀 2, 실패 없음"
        );
        assert_eq!(
            snapshot_keys(&day),
            [
                "2026-03-25|AAPL",
                "2026-03-26|005930",
                "2026-03-26|000660",
                "2026-03-26|AAPL"
            ]
            .into_iter()
            .map(String::from)
            .collect()
        );
    }

    #[test]
    fn holding_snapshots_without_a_finished_close_are_not_written() {
        let blind = setup("snapshot-calendar");
        blind.fake.route(
            "GET",
            "/api/v1/market-calendar/KR",
            None,
            vec![server_error()],
        );
        let unknown = blind.run();
        assert_eq!(unknown.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(
            line_of(&unknown.stdout, "보유 종목"),
            "보유 종목: 새 항목 0, 건너뜀 0, 장 마감 전 1, 실패 선행 소스 실패"
        );
        assert_eq!(snapshot_keys(&blind), BTreeSet::new());

        let gap = setup("snapshot-gap");
        let mut early_close = calendar_us();
        early_close["result"]["today"]["dayMarket"]["endTime"] = json!("2026-03-26T15:00:00+09:00");
        gap.fake
            .route("GET", "/api/v1/market-calendar/US", None, ok(&early_close));
        let between = gap.run();
        assert_eq!(between.exit, CollectExit::Success, "{}", between.stdout);
        assert_eq!(
            line_of(&between.stdout, "보유 종목"),
            "보유 종목: 새 항목 2, 건너뜀 0, 장 마감 전 1, 실패 없음"
        );
        assert!(
            !snapshot_keys(&gap).iter().any(|key| key.ends_with("AAPL")),
            "{:?}",
            snapshot_keys(&gap)
        );
    }

    #[test]
    fn calendar_rows_take_the_latest_answer_for_the_same_day() {
        let setup = setup("calendar-update");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let mut revised = calendar_kr();
        revised["result"]["today"]["integrated"]["afterMarket"]["endTime"] =
            json!("2026-03-26T19:00:00+09:00");
        setup
            .fake
            .route("GET", "/api/v1/market-calendar/KR", None, ok(&revised));
        let outcome = setup.run();
        assert_eq!(
            line_of(&outcome.stdout, "시장 달력"),
            "시장 달력: 새 항목 0, 건너뜀 6, 실패 없음"
        );
        let today = setup
            .lines("market_calendar.jsonl")
            .into_iter()
            .find(|line| line["market"] == "KR" && line["date"] == "2026-03-26")
            .expect("today");
        assert!(
            today.to_string().contains("2026-03-26T19:00:00+09:00"),
            "{today}"
        );
        assert!(
            !today.to_string().contains("2026-03-26T20:00:00+09:00"),
            "{today}"
        );
        assert_eq!(setup.lines("market_calendar.jsonl").len(), 6);
    }

    #[test]
    fn repaired_damage_in_output_files_is_reported() {
        let setup = setup("damage");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let prices = setup.read("daily_price.jsonl");
        let mut damaged = String::new();
        for (index, line) in prices.lines().enumerate() {
            damaged.push_str(line);
            damaged.push('\n');
            if index == 1 {
                damaged.push_str("{\"kind\":\"daily_price\",\"date\"\n");
            }
        }
        std::fs::write(setup.out_dir().join("daily_price.jsonl"), damaged).expect("damage");
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        assert_eq!(
            line_of(&outcome.stdout, "일봉"),
            "일봉: 새 항목 0, 건너뜀 6, 손상 복구 1, 실패 없음"
        );
        assert_eq!(setup.read("daily_price.jsonl"), prices);
    }

    fn listed_rows() -> Vec<Value> {
        transactions()["result"]["transactions"]
            .as_array()
            .expect("rows")
            .clone()
    }

    fn without_sell() -> Vec<Value> {
        listed_rows()
            .into_iter()
            .filter(|row| row["transactionType"] != "SELL")
            .collect()
    }

    fn listing(rows: &[Value]) -> Value {
        json!({"result": {"transactions": rows, "nextCursor": null, "hasNext": false}})
    }

    fn bond_and_option() -> [Value; 2] {
        let mut bond = trade(
            "BUY",
            "US",
            "AAPL",
            ["1", "985", "985", "0", "0"],
            ["2026-03-20", "2026-03-20T05:40:00+09:00"],
        );
        bond["symbol"] = Value::Null;
        bond["assetClass"] = json!("BOND");
        bond["isinCode"] = json!("US912810TV08");
        let mut option = trade(
            "BUY",
            "US",
            "AAPL261218C00150000",
            ["2", "1.35", "270", "0.27", "0"],
            ["2026-03-20", "2026-03-20T05:40:00+09:00"],
        );
        option["assetClass"] = json!("OPTION");
        option["isinCode"] = Value::Null;
        [bond, option]
    }

    #[test]
    fn bonds_and_options_are_skipped_as_non_stock_without_blocking_cancellation() {
        let later = setup("non-stock");
        assert_eq!(later.run().exit, CollectExit::Success);
        let mut rows = without_sell();
        rows.extend(bond_and_option());
        later
            .fake
            .route("GET", "/api/v1/transactions", None, ok(&listing(&rows)));
        let outcome = later.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        assert_eq!(
            line_of(&outcome.stdout, "거래 내역"),
            "거래 내역: 새 항목 0, 건너뜀 6, 취소 반영 1, 주식 외 2, 실패 없음"
        );
        let kept = later.lines("transaction.jsonl");
        assert_eq!(kept.len(), 3);
        assert_eq!(
            keyed(&kept, &["symbol", "side"]),
            ["AAPL|buy", "005930|buy"]
                .into_iter()
                .map(String::from)
                .collect()
        );

        let fresh = setup("non-stock-first");
        let mut first = listed_rows();
        first.extend(bond_and_option());
        fresh
            .fake
            .route("GET", "/api/v1/transactions", None, ok(&listing(&first)));
        let initial = fresh.run();
        assert_eq!(initial.exit, CollectExit::Success, "{}", initial.stdout);
        assert_eq!(
            line_of(&initial.stdout, "거래 내역"),
            "거래 내역: 새 항목 4, 건너뜀 3, 주식 외 2, 실패 없음"
        );
        assert!(
            !fresh
                .read("transaction.jsonl")
                .contains("AAPL261218C00150000")
        );
    }

    #[test]
    fn null_required_values_fail_but_only_hold_back_overlapping_rows() {
        let setup = setup("null-price");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let mut rows = without_sell();
        rows[3]["filledPrice"] = Value::Null;
        setup
            .fake
            .route("GET", "/api/v1/transactions", None, ok(&listing(&rows)));
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::LoadPartiallyFailed);
        assert_eq!(
            line_of(&outcome.stdout, "거래 내역"),
            "거래 내역: 새 항목 0, 건너뜀 4, 취소 반영 1, 실패 응답 형식"
        );
        let kept = setup.lines("transaction.jsonl");
        assert_eq!(kept.len(), 3);
        assert_eq!(
            keyed(&kept, &["symbol", "side", "processed_at"]),
            [
                "AAPL|buy|2026-03-20T05:40:00+09:00",
                "005930|buy|2026-03-18T06:10:00+09:00",
            ]
            .into_iter()
            .map(String::from)
            .collect()
        );
    }

    #[test]
    fn parent_steps_in_the_output_folder_are_refused() {
        let setup = setup("parent-steps");
        let repo = setup.scratch.0.join("repo");
        std::fs::create_dir_all(repo.join(".git")).expect("git");
        let sneaky = setup
            .scratch
            .0
            .join("not-yet")
            .join("..")
            .join("repo")
            .join("data");
        let plain = setup.scratch.0.join("elsewhere").join("..").join("out");
        for out in [sneaky, plain] {
            let outcome = setup.run_with(
                &FULL_ENV,
                &[
                    "toss",
                    "--out-dir",
                    out.to_str().expect("utf8"),
                    "--app-stopped",
                ],
            );
            assert_eq!(
                outcome.exit,
                CollectExit::ConfigInvalid,
                "{}",
                outcome.stdout
            );
            assert!(outcome.stderr.contains(".."), "{}", outcome.stderr);
            assert_eq!(outcome.stdout, "");
        }
        assert!(!repo.join("data").exists());
        assert!(!setup.scratch.0.join("not-yet").exists());
        assert!(!setup.scratch.0.join("out").exists());
        assert!(!setup.lock_path().exists());
        assert_eq!(setup.fake.requests(), Vec::new());
    }

    #[test]
    fn non_utf8_lines_are_dropped_as_damage_instead_of_rewritten() {
        let setup = setup("non-utf8");
        assert_eq!(setup.run().exit, CollectExit::Success);
        let before = setup.read("transaction.jsonl");
        let path = setup.out_dir().join("transaction.jsonl");
        let marker = "\"name\":\"";
        let at = before.find(marker).expect("name") + marker.len();
        let mut bytes = before.as_bytes()[..at].to_vec();
        bytes.push(0xFF);
        bytes.extend_from_slice(&before.as_bytes()[at..]);
        std::fs::write(&path, bytes).expect("damage");
        let outcome = setup.run();
        assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
        assert_eq!(
            line_of(&outcome.stdout, "거래 내역"),
            "거래 내역: 새 항목 1, 건너뜀 4, 손상 복구 1, 실패 없음"
        );
        let after = std::fs::read_to_string(&path).expect("utf8 trades");
        assert!(!after.contains('\u{FFFD}'), "{after}");
        assert_eq!(after.lines().count(), 4);
        assert_eq!(
            after.lines().collect::<BTreeSet<&str>>(),
            before.lines().collect::<BTreeSet<&str>>()
        );
    }

    mod account_summary_cases {
        use std::future::Future;
        use std::sync::Arc;

        use application::{BrokerRead, Clock, EventBus, SecretValue};
        use broker_toss::{
            TokenError, TokenManager, TokenRenewal, TossAccountRead, TossEndpoint, TossHttpClient,
            TossTimestamp,
        };
        use domain::{
            AccountId, Allocation, AssetInstrument, Concentration, ConcentrationDisplay, Currency,
            DisplayPrecision, FxPair, FxRate, FxRateKind, FxSource, MasterInstrumentFacts,
            NumericInput, Portfolio, Ratio, SectorAssignments, TimeInterval, Timestamp,
            display_percent,
        };
        use serde_json::{Value, json};
        use stock_collect::exit::CollectExit;
        use stock_collect::secret_store::EnvSecretStore;

        use testkit::FakeTossReply;

        use super::{
            FULL_ENV, Setup, VirtualTime, line_of, ok, server_error, setup, snapshot_keys,
        };

        const RATE_PATH: &str = "/api/v1/exchange-rate";

        #[derive(Clone)]
        struct ReadClock(Arc<VirtualTime>);

        impl Clock for ReadClock {
            fn now(&self) -> Timestamp {
                self.0.at()
            }
        }

        struct NoRenewal;

        impl TokenRenewal for NoRenewal {
            fn close(&self) -> impl Future<Output = Result<(), TokenError>> + Send {
                std::future::ready(Ok(()))
            }
            fn reconnect(
                &self,
                _: &SecretValue,
            ) -> impl Future<Output = Result<(), TokenError>> + Send {
                std::future::ready(Ok(()))
            }
            fn resubscribe(&self) -> impl Future<Output = Result<(), TokenError>> + Send {
                std::future::ready(Ok(()))
            }
            fn reconcile_orders(
                &self,
                _: &SecretValue,
            ) -> impl Future<Output = Result<(), TokenError>> + Send {
                std::future::ready(Ok(()))
            }
        }

        fn instant(text: &str) -> Timestamp {
            TossTimestamp::try_from(text).expect("time").into_domain()
        }

        fn rate_body(valid_from: &str, valid_until: &str) -> Value {
            json!({"result": {"baseCurrency": "USD", "quoteCurrency": "KRW", "rate": "1351", "midRate": "1350.5",
                "basisPoint": "0", "rateChangeType": "UP", "validFrom": valid_from, "validUntil": valid_until}})
        }

        fn fixture_rate() -> FxRate {
            FxRate::parse(
                &NumericInput::try_new("1350.5").expect("rate"),
                FxPair::UsdKrw,
                FxRateKind::Mid,
                TimeInterval::try_new(
                    instant("2026-03-26T09:00:00+09:00"),
                    instant("2026-03-27T09:00:00+09:00"),
                )
                .expect("interval"),
                FxSource::TossOpenApi,
            )
            .expect("fx")
        }

        fn direct_allocation(setup: &Setup, rate: Option<FxRate>) -> Allocation {
            let time = Arc::new(VirtualTime::default());
            let clock = ReadClock(Arc::clone(&time));
            let client = TossHttpClient::new(
                &TossEndpoint::local(setup.fake.port()).expect("loopback"),
                Arc::new(clock.clone()),
                time,
            )
            .expect("client");
            let reader = TossAccountRead::new(
                TokenManager::new(
                    client,
                    EnvSecretStore::from_env(&FULL_ENV),
                    clock.clone(),
                    NoRenewal,
                    Arc::new(EventBus::default()),
                ),
                clock,
                MasterInstrumentFacts::try_new(Vec::new()).expect("facts"),
            )
            .showing_unmatched_holdings();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            runtime.block_on(async {
                let id = AccountId::new(413);
                let observation = reader.holdings(&id).await.expect("holdings");
                let krw = reader.buying_power(&id, Currency::Krw).await.expect("krw");
                let usd = reader.buying_power(&id, Currency::Usd).await.expect("usd");
                let portfolio =
                    Portfolio::new(observation.holdings().to_vec(), krw, usd).expect("portfolio");
                Allocation::new(&portfolio.evaluate(rate), &SectorAssignments::default())
            })
        }

        fn hundredths(units: u32) -> String {
            format!(
                "{}.{:02}",
                units.checked_div(100).expect("whole"),
                units.checked_rem(100).expect("part")
            )
        }

        fn percent(display: &ConcentrationDisplay) -> String {
            let ratio = Ratio::parse(&NumericInput::try_new(display.as_str()).expect("input"))
                .expect("ratio");
            display_percent(&ratio, DisplayPrecision::try_new(2).expect("precision"))
                .as_str()
                .to_owned()
        }

        fn won(value: &Value) -> i64 {
            value
                .as_str()
                .expect("won text")
                .parse::<i64>()
                .expect("whole won")
        }

        fn holding_weights(allocation: &Allocation) -> Vec<(String, u32)> {
            allocation
                .assets()
                .instruments()
                .as_ref()
                .expect("weights")
                .entries()
                .iter()
                .filter_map(|entry| match entry.key() {
                    AssetInstrument::Holding(instrument) => Some((
                        instrument.symbol().as_str().to_owned(),
                        entry.display().units().as_u32(),
                    )),
                    AssetInstrument::Cash(_) => None,
                })
                .collect()
        }

        fn row_of<'rows>(rows: &'rows [Value], symbol: &str) -> &'rows Value {
            rows.iter()
                .find(|row| row["symbol"] == symbol)
                .expect("row")
        }

        fn held(setup: &Setup) -> Vec<Value> {
            let current = setup.lines("current_holdings.jsonl");
            assert_eq!(current.len(), 1);
            current[0]["holdings"].as_array().expect("holdings").clone()
        }

        fn only_summary(setup: &Setup) -> Value {
            let lines = setup.lines("account_summary.jsonl");
            assert_eq!(lines.len(), 1, "{lines:?}");
            lines[0].clone()
        }

        fn domestic_only(setup: &Setup) {
            setup
                .fake
                .route("GET", "/api/v1/holdings", None, ok(&domestic_body()));
            setup.fake.route(
                "GET",
                "/api/v1/buying-power",
                Some("currency=USD"),
                ok(&json!({"result": {"currency": "USD", "cashBuyingPower": "0"}})),
            );
        }

        fn domestic_body() -> Value {
            let mut body = super::holdings();
            for pointer in [
                "/totalPurchaseAmount/usd",
                "/marketValue/amount/usd",
                "/marketValue/amountAfterCost/usd",
                "/profitLoss/amount/usd",
                "/profitLoss/amountAfterCost/usd",
                "/dailyProfitLoss/amount/usd",
            ] {
                *body.pointer_mut(&format!("/result{pointer}")).expect("usd") = json!("0");
            }
            let items = body["result"]["items"].as_array_mut().expect("items");
            items.retain(|item| item["symbol"] != "AAPL");
            body
        }

        fn rate_requests(setup: &Setup) -> usize {
            setup
                .fake
                .requests()
                .iter()
                .filter(|seen| seen.path() == RATE_PATH)
                .count()
        }

        fn assert_total_is_the_row_sum(setup: &Setup) {
            let rows = held(setup);
            let summed: i64 = rows.iter().map(|row| won(&row["market_value_krw"])).sum();
            let summary = only_summary(setup);
            assert_eq!(won(&summary["total_market_value_krw"]), summed, "{summary}");
            assert_eq!(
                won(&summary["total_assets_krw"]),
                summed
                    .checked_add(won(&summary["cash_krw"]))
                    .expect("assets"),
                "{summary}"
            );
        }

        #[test]
        fn summary_total_equals_the_won_sum_of_current_holdings_with_and_without_us_stocks() {
            let mixed = setup("summary-mixed");
            assert_eq!(mixed.run().exit, CollectExit::Success);
            assert_total_is_the_row_sum(&mixed);
            let summary = only_summary(&mixed);
            assert_eq!(summary["kind"], "account_summary");
            assert_eq!(summary["date"], "2026-03-26");
            assert_eq!(summary["account"], "계좌 1");
            assert_eq!(summary["total_market_value_krw"], "10510643");
            assert_eq!(summary["cash_krw"], "9727459");
            assert_eq!(summary["fx_rate"], "1350.5");
            assert_eq!(summary["fx_as_of"], "2026-03-25T16:00:00+09:00");
            assert_eq!(summary["daily_pnl_krw"], "143763");
            assert!(summary.get("realized_pnl_krw").is_none(), "{summary}");
            assert_eq!(rate_requests(&mixed), 1);

            let domestic = setup("summary-domestic");
            domestic_only(&domestic);
            assert_eq!(domestic.run().exit, CollectExit::Success);
            assert_total_is_the_row_sum(&domestic);
            let alone = only_summary(&domestic);
            assert_eq!(alone["total_market_value_krw"], "8100000");
            assert!(alone.get("fx_rate").is_none(), "{alone}");
            assert_eq!(rate_requests(&domestic), 0);
        }

        #[test]
        fn summary_and_holding_weights_equal_direct_domain_results() {
            let setup = setup("summary-domain");
            assert_eq!(setup.run().exit, CollectExit::Success);
            let allocation = direct_allocation(&setup, Some(fixture_rate()));
            let concentration = Concentration::new(&allocation);
            let metrics = concentration.status().metrics().expect("metrics");
            let summary = only_summary(&setup);
            assert_eq!(summary["hhi"], metrics.hhi().display().as_str());
            assert_eq!(
                summary["effective_holdings"],
                metrics.effective_count().display().as_str()
            );
            assert_eq!(
                summary["top3_weight"],
                percent(&metrics.top_three().display())
            );
            assert_eq!(
                summary["max_holding_weight"],
                percent(&metrics.top_one().display())
            );
            let entries = allocation
                .assets()
                .instruments()
                .as_ref()
                .expect("weights")
                .entries();
            let all_units: u32 = entries
                .iter()
                .map(|entry| entry.display().units().as_u32())
                .sum();
            assert_eq!(all_units, 10_000);
            let rows = held(&setup);
            let mut holding_units = 0_u32;
            for (symbol, units) in holding_weights(&allocation) {
                holding_units = holding_units.checked_add(units).expect("units");
                let row = row_of(&rows, &symbol);
                assert_eq!(row["weight"], hundredths(units), "{row}");
            }
            let shown: u32 = rows
                .iter()
                .map(|row| {
                    row["weight"]
                        .as_str()
                        .expect("weight")
                        .replace('.', "")
                        .parse::<u32>()
                        .expect("hundredths")
                })
                .sum();
            assert_eq!(shown, holding_units);
        }

        #[test]
        fn holding_caps_and_account_concentration_follow_domain_defaults() {
            let setup = setup("summary-caps");
            assert_eq!(setup.run().exit, CollectExit::Success);
            let rows = held(&setup);
            let caps: Vec<(&str, &str, &str)> = rows
                .iter()
                .map(|row| {
                    (
                        row["symbol"].as_str().expect("symbol"),
                        row["concentration"].as_str().expect("concentration"),
                        row["sector"].as_str().expect("sector"),
                    )
                })
                .collect();
            assert_eq!(
                caps,
                [
                    ("005930", "상한 초과", "미분류"),
                    ("000660", "정상", "미분류"),
                    ("AAPL", "주의", "미분류")
                ]
            );
            assert_eq!(only_summary(&setup)["concentration"], "쏠림");
        }

        fn assert_without_rate(setup: &Setup) {
            let outcome = setup.run();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert!(
                line_of(&outcome.stdout, "계좌").ends_with("실패 환율 없음"),
                "{}",
                outcome.stdout
            );
            assert_eq!(setup.read("current_holdings.jsonl"), "");
            assert_eq!(setup.read("account_summary.jsonl"), "");
            assert_eq!(setup.read("holding_snapshot.jsonl"), "");
            let account = setup.lines("account.jsonl");
            assert_eq!(account.len(), 1);
            assert_eq!(account[0]["cash_buying_power_usd"], "3500.525");
        }

        #[test]
        fn stale_missing_broken_or_failing_rates_write_no_account_figures_and_exit_nine() {
            let stale = setup("rate-stale");
            stale.fake.route(
                "GET",
                RATE_PATH,
                None,
                ok(&rate_body(
                    "2026-03-23T15:59:00+09:00",
                    "2026-03-24T09:00:00+09:00",
                )),
            );
            assert_without_rate(&stale);

            let broken = setup("rate-broken");
            broken.fake.route(
                "GET",
                RATE_PATH,
                None,
                ok(&json!({"result": {"baseCurrency": "USD", "quoteCurrency": "KRW", "midRate": "abc",
                    "validFrom": "2026-03-26T09:00:00+09:00", "validUntil": "2026-03-27T09:00:00+09:00"}})),
            );
            assert_without_rate(&broken);

            let failing = setup("rate-failing");
            failing
                .fake
                .route("GET", RATE_PATH, None, vec![server_error(); 8]);
            assert_without_rate(&failing);

            let missing = setup("rate-missing");
            missing.fake.route(
                "GET",
                RATE_PATH,
                None,
                vec![FakeTossReply::status(
                    404,
                    &json!({"error": {"code": "not-found"}}),
                )],
            );
            assert_without_rate(&missing);
        }

        #[test]
        fn a_rate_inside_seventy_two_hours_is_used() {
            let setup = setup("rate-recent");
            setup.fake.route(
                "GET",
                RATE_PATH,
                None,
                ok(&rate_body(
                    "2026-03-23T16:00:00+09:00",
                    "2026-03-24T09:00:00+09:00",
                )),
            );
            assert_eq!(setup.run().exit, CollectExit::Success);
            let summary = only_summary(&setup);
            assert_eq!(summary["fx_as_of"], "2026-03-23T16:00:00+09:00");
            assert_eq!(summary["total_market_value_krw"], "10510643");
        }

        #[test]
        fn every_toss_request_including_the_rate_is_a_get_except_token_issue() {
            let setup = setup("rate-get");
            assert_eq!(setup.run().exit, CollectExit::Success);
            let requests = setup.fake.requests();
            let others: Vec<(String, String)> = requests
                .iter()
                .filter(|seen| seen.verb != "GET")
                .map(|seen| (seen.verb.clone(), seen.path().to_owned()))
                .collect();
            assert_eq!(others, [("POST".to_owned(), "/oauth2/token".to_owned())]);
            let rate: Vec<&str> = requests
                .iter()
                .filter(|seen| seen.path() == RATE_PATH)
                .map(|seen| seen.target.as_str())
                .collect();
            assert_eq!(
                rate,
                ["/api/v1/exchange-rate?baseCurrency=USD&quoteCurrency=KRW"]
            );
        }

        #[test]
        fn a_same_day_rerun_updates_the_one_summary_line_and_a_new_day_adds_one() {
            let setup = setup("summary-rerun");
            assert_eq!(setup.run().exit, CollectExit::Success);
            assert_eq!(only_summary(&setup)["cash_krw"], "9727459");
            setup.fake.route(
                "GET",
                "/api/v1/buying-power",
                Some("currency=KRW"),
                ok(&json!({"result": {"currency": "KRW", "cashBuyingPower": "6000000"}})),
            );
            assert_eq!(setup.run().exit, CollectExit::Success);
            let updated = only_summary(&setup);
            assert_eq!(updated["cash_krw"], "10727459");
            assert_eq!(updated["date"], "2026-03-26");
            setup.shift_hours(24);
            setup.fake.route(
                "GET",
                RATE_PATH,
                None,
                ok(&rate_body(
                    "2026-03-27T09:00:00+09:00",
                    "2026-03-28T09:00:00+09:00",
                )),
            );
            assert_ne!(setup.run().exit, CollectExit::TossFailed);
            let lines = setup.lines("account_summary.jsonl");
            let dates: Vec<&str> = lines
                .iter()
                .map(|line| line["date"].as_str().expect("date"))
                .collect();
            assert_eq!(dates, ["2026-03-26", "2026-03-27"]);
        }

        #[test]
        fn selling_a_holding_drops_it_and_recomputes_weights() {
            let setup = setup("summary-sold");
            assert_eq!(setup.run().exit, CollectExit::Success);
            let before = held(&setup);
            assert_eq!(before.len(), 3);
            let mut body = super::holdings();
            let items = body["result"]["items"].as_array_mut().expect("items");
            items.retain(|item| item["symbol"] != "000660");
            for group in ["marketValue", "profitLoss"] {
                body["result"][group]["amount"]["krw"] = json!("7200000");
            }
            body["result"]["profitLoss"]["amount"]["krw"] = json!("700000");
            body["result"]["totalPurchaseAmount"]["krw"] = json!("6500000");
            setup.fake.route("GET", "/api/v1/holdings", None, ok(&body));
            assert_eq!(setup.run().exit, CollectExit::Success);
            let after = held(&setup);
            let symbols: Vec<&str> = after
                .iter()
                .map(|row| row["symbol"].as_str().expect("symbol"))
                .collect();
            assert_eq!(symbols, ["005930", "AAPL"]);
            let allocation = direct_allocation(&setup, Some(fixture_rate()));
            for (symbol, units) in holding_weights(&allocation) {
                let row = row_of(&after, &symbol);
                assert_eq!(row["weight"], hundredths(units), "{row}");
            }
            let samsung_before = before
                .iter()
                .find(|row| row["symbol"] == "005930")
                .expect("before");
            let samsung_after = after
                .iter()
                .find(|row| row["symbol"] == "005930")
                .expect("after");
            assert_ne!(samsung_before["weight"], samsung_after["weight"]);
            assert_total_is_the_row_sum(&setup);
            assert_eq!(only_summary(&setup)["total_market_value_krw"], "9610643");
        }

        fn rate_fails(setup: &Setup) {
            setup
                .fake
                .route("GET", RATE_PATH, None, vec![server_error(); 8]);
        }

        fn rate_returns(setup: &Setup) {
            setup.fake.route(
                "GET",
                RATE_PATH,
                None,
                ok(&rate_body(
                    "2026-03-25T16:00:00+09:00",
                    "2026-03-26T16:00:00+09:00",
                )),
            );
        }

        #[test]
        fn a_rejected_holding_keeps_current_holdings_and_the_summary_from_the_last_run() {
            let setup = setup("summary-rejected");
            assert_eq!(setup.run().exit, CollectExit::Success);
            let current = setup.read("current_holdings.jsonl");
            let summary = setup.read("account_summary.jsonl");
            let mut body = super::holdings();
            let items = body["result"]["items"].as_array_mut().expect("items");
            items[1]["averagePurchasePrice"] = json!("80000.0000000000001");
            items[0]["quantity"] = json!("200");
            items[0]["marketValue"]["amount"] = json!("14400000");
            setup.fake.route("GET", "/api/v1/holdings", None, ok(&body));
            let outcome = setup.run();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert!(
                line_of(&outcome.stdout, "계좌").ends_with("실패 레코드 거부"),
                "{}",
                outcome.stdout
            );
            assert_eq!(setup.read("current_holdings.jsonl"), current);
            assert_eq!(setup.read("account_summary.jsonl"), summary);
        }

        #[test]
        fn a_reported_dollar_total_a_cent_off_the_rows_still_weighs_every_holding() {
            let setup = setup("summary-cent");
            let mut body = super::holdings();
            body["result"]["marketValue"]["amount"]["usd"] = json!("1785.01");
            setup.fake.route("GET", "/api/v1/holdings", None, ok(&body));
            let outcome = setup.run();
            assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
            let rows = held(&setup);
            let allocation = direct_allocation(&setup, Some(fixture_rate()));
            for (symbol, units) in holding_weights(&allocation) {
                let row = row_of(&rows, &symbol);
                assert_eq!(row["weight"], hundredths(units), "{row}");
                assert_ne!(row["concentration"], "계산 불가", "{row}");
            }
            assert_eq!(rows.len(), 3);
            assert_total_is_the_row_sum(&setup);
            let metrics = Concentration::new(&allocation);
            let summary = only_summary(&setup);
            assert_eq!(
                summary["max_holding_weight"],
                percent(
                    &metrics
                        .status()
                        .metrics()
                        .expect("metrics")
                        .top_one()
                        .display()
                )
            );
            assert_eq!(summary["concentration"], "쏠림", "{summary}");
        }

        #[test]
        fn a_closed_market_without_a_rate_writes_no_snapshot_until_a_complete_run() {
            let setup = setup("summary-unwritten");
            rate_fails(&setup);
            let outcome = setup.run();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert_eq!(
                line_of(&outcome.stdout, "보유 종목"),
                "보유 종목: 새 항목 0, 건너뜀 0, 장 마감 전 1, 스냅샷 못 씀 2, 실패 없음"
            );
            assert_eq!(snapshot_keys(&setup).len(), 0);

            rate_returns(&setup);
            let again = setup.run();
            assert_eq!(again.exit, CollectExit::Success, "{}", again.stdout);
            assert_eq!(snapshot_keys(&setup).len(), 2);
            for snapshot in setup.lines("holding_snapshot.jsonl") {
                assert!(snapshot["holding"].get("weight").is_some(), "{snapshot}");
            }
        }

        fn quantity_doubled() -> Value {
            let mut body = super::holdings();
            let items = body["result"]["items"].as_array_mut().expect("items");
            items[0]["quantity"] = json!("200");
            items[0]["marketValue"]["amount"] = json!("14400000");
            body
        }

        #[test]
        fn a_rerun_without_a_rate_keeps_both_files_from_the_last_complete_run() {
            let setup = setup("summary-kept");
            assert_eq!(setup.run().exit, CollectExit::Success);
            let current = setup.read("current_holdings.jsonl");
            let summary = setup.read("account_summary.jsonl");
            let snapshots = setup.read("holding_snapshot.jsonl");
            setup
                .fake
                .route("GET", "/api/v1/holdings", None, ok(&quantity_doubled()));
            rate_fails(&setup);
            let outcome = setup.run();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert!(
                line_of(&outcome.stdout, "계좌").ends_with("실패 환율 없음"),
                "{}",
                outcome.stdout
            );
            assert_eq!(setup.read("current_holdings.jsonl"), current);
            assert_eq!(setup.read("account_summary.jsonl"), summary);
            assert_eq!(setup.read("holding_snapshot.jsonl"), snapshots);
            assert_eq!(row_of(&held(&setup), "005930")["quantity"], "100");

            let first = super::setup("summary-first-without-rate");
            rate_fails(&first);
            assert_eq!(first.run().exit, CollectExit::LoadPartiallyFailed);
            assert_eq!(first.read("account_summary.jsonl"), "");
            assert_eq!(first.read("current_holdings.jsonl"), "");
            rate_returns(&first);
            assert_eq!(first.run().exit, CollectExit::Success);
            assert_eq!(only_summary(&first)["total_assets_krw"], "20238102");
            assert_total_is_the_row_sum(&first);
        }

        #[test]
        fn dollar_cash_needs_a_rate_but_a_domestic_account_without_it_does_not() {
            let setup = setup("summary-dollar-cash");
            domestic_only(&setup);
            setup.fake.route(
                "GET",
                "/api/v1/buying-power",
                Some("currency=USD"),
                ok(&json!({"result": {"currency": "USD", "cashBuyingPower": "3500.525"}})),
            );
            rate_fails(&setup);
            let outcome = setup.run();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert!(
                line_of(&outcome.stdout, "계좌").ends_with("실패 환율 없음"),
                "{}",
                outcome.stdout
            );
            assert_eq!(setup.read("current_holdings.jsonl"), "");
            assert_eq!(setup.read("account_summary.jsonl"), "");
            assert_eq!(snapshot_keys(&setup).len(), 0);

            let domestic = super::setup("summary-domestic-no-rate");
            domestic_only(&domestic);
            rate_fails(&domestic);
            let alone = domestic.run();
            assert_eq!(alone.exit, CollectExit::Success, "{}", alone.stdout);
            assert_total_is_the_row_sum(&domestic);
            assert_eq!(only_summary(&domestic)["total_assets_krw"], "13100000");
            assert_eq!(rate_requests(&domestic), 0);
        }

        fn label_of(line: &Value) -> String {
            line["account"].as_str().expect("account").to_owned()
        }

        fn by_account(setup: &Setup, name: &str) -> Vec<(String, Value)> {
            setup
                .lines(name)
                .into_iter()
                .map(|line| (label_of(&line), line))
                .collect()
        }

        fn two_holdings(setup: &Setup, second: &Value) {
            setup.fake.route(
                "GET",
                "/api/v1/holdings",
                None,
                vec![
                    FakeTossReply::ok(&domestic_body()),
                    FakeTossReply::ok(second),
                ],
            );
        }

        #[test]
        fn only_the_incomplete_account_keeps_its_last_run_when_another_is_complete() {
            let setup = setup("summary-two-accounts");
            setup.fake.route(
                "GET",
                "/api/v1/accounts",
                None,
                ok(&super::two_brokerage(413, 520)),
            );
            two_holdings(&setup, &super::holdings());
            setup.fake.route(
                "GET",
                "/api/v1/buying-power",
                Some("currency=USD"),
                ok(&json!({"result": {"currency": "USD", "cashBuyingPower": "0"}})),
            );
            assert_eq!(setup.run().exit, CollectExit::Success);
            let current = by_account(&setup, "current_holdings.jsonl");
            let summary = by_account(&setup, "account_summary.jsonl");
            assert_eq!(current.len(), 2);
            assert_eq!(summary.len(), 2);

            two_holdings(&setup, &quantity_doubled());
            setup.fake.route(
                "GET",
                "/api/v1/buying-power",
                Some("currency=KRW"),
                ok(&json!({"result": {"currency": "KRW", "cashBuyingPower": "6000000"}})),
            );
            rate_fails(&setup);
            let outcome = setup.run();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert!(
                line_of(&outcome.stdout, "계좌").ends_with("실패 환율 없음"),
                "{}",
                outcome.stdout
            );
            let later = by_account(&setup, "account_summary.jsonl");
            assert_eq!(later.len(), 2);
            assert_eq!(later[0].0, summary[0].0);
            assert_eq!(later[0].1["cash_krw"], "6000000");
            assert_eq!(later[1], summary[1]);
            let held_later = by_account(&setup, "current_holdings.jsonl");
            assert_eq!(held_later.len(), 2);
            assert_eq!(held_later[1], current[1]);
        }

        fn etf_held() -> Value {
            let mut body = super::holdings();
            body["result"]["items"][1]["symbol"] = json!("069500");
            body
        }

        fn sectors(setup: &Setup) -> Vec<(String, String)> {
            held(setup)
                .iter()
                .map(|row| {
                    (
                        row["symbol"].as_str().expect("symbol").to_owned(),
                        row["sector"].as_str().expect("sector").to_owned(),
                    )
                })
                .collect()
        }

        #[test]
        fn a_failed_master_lookup_keeps_the_account_from_the_last_run() {
            let setup = setup("summary-master-failed");
            setup
                .fake
                .route("GET", "/api/v1/holdings", None, ok(&etf_held()));
            assert_eq!(setup.run().exit, CollectExit::Success);
            assert_eq!(row_of(&held(&setup), "069500")["sector"], "ETF");
            let current = setup.read("current_holdings.jsonl");
            let summary = setup.read("account_summary.jsonl");
            let snapshots = setup.read("holding_snapshot.jsonl");
            setup.fake.route(
                "GET",
                "/api/v1/stocks/all",
                Some("market=KOSPI"),
                vec![server_error(); 8],
            );
            let outcome = setup.run();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert!(
                line_of(&outcome.stdout, "계좌").ends_with("실패 종목 마스터 없음"),
                "{}",
                outcome.stdout
            );
            assert_eq!(setup.read("current_holdings.jsonl"), current);
            assert_eq!(setup.read("account_summary.jsonl"), summary);
            assert_eq!(setup.read("holding_snapshot.jsonl"), snapshots);
        }

        #[test]
        fn a_holding_missing_or_delisted_in_a_fetched_master_is_unclassified() {
            let setup = setup("summary-delisted");
            setup
                .fake
                .route("GET", "/api/v1/holdings", None, ok(&etf_held()));
            assert_eq!(setup.run().exit, CollectExit::Success);
            let mut delisted = super::detail_kr();
            delisted["result"][0]["status"] = json!("DELISTED");
            setup
                .fake
                .route("GET", "/api/v1/stocks", None, ok(&delisted));
            let outcome = setup.run();
            assert_eq!(outcome.exit, CollectExit::Success, "{}", outcome.stdout);
            assert_eq!(
                sectors(&setup),
                [
                    (String::from("005930"), String::from("미분류")),
                    (String::from("069500"), String::from("미분류")),
                    (String::from("AAPL"), String::from("미분류")),
                ]
            );
            assert_eq!(only_summary(&setup)["max_sector_weight"], "100.00");
        }

        #[test]
        fn a_rate_more_than_ten_minutes_ahead_of_the_run_is_refused() {
            let edge = setup("rate-ahead-edge");
            edge.fake.route(
                "GET",
                RATE_PATH,
                None,
                ok(&rate_body(
                    "2026-03-26T16:10:00+09:00",
                    "2026-03-27T09:00:00+09:00",
                )),
            );
            assert_eq!(edge.run().exit, CollectExit::Success);
            assert_eq!(only_summary(&edge)["fx_as_of"], "2026-03-26T16:10:00+09:00");

            let ahead = setup("rate-ahead");
            ahead.fake.route(
                "GET",
                RATE_PATH,
                None,
                ok(&rate_body(
                    "2026-03-26T16:10:01+09:00",
                    "2026-03-27T09:00:00+09:00",
                )),
            );
            assert_without_rate(&ahead);
        }

        fn assert_kept_with(setup: &Setup, before: &[String; 3], reason: &str) {
            let outcome = setup.run();
            assert_eq!(
                outcome.exit,
                CollectExit::LoadPartiallyFailed,
                "{}",
                outcome.stdout
            );
            assert!(
                line_of(&outcome.stdout, "계좌").ends_with(reason),
                "{}",
                outcome.stdout
            );
            assert_eq!(setup.read("current_holdings.jsonl"), before[0]);
            assert_eq!(setup.read("account_summary.jsonl"), before[1]);
            assert_eq!(setup.read("holding_snapshot.jsonl"), before[2]);
        }

        fn written(setup: &Setup) -> [String; 3] {
            [
                setup.read("current_holdings.jsonl"),
                setup.read("account_summary.jsonl"),
                setup.read("holding_snapshot.jsonl"),
            ]
        }

        #[test]
        fn a_holding_dropped_from_a_fetched_master_keeps_the_account_from_the_last_run() {
            let setup = setup("summary-master-dropped");
            setup
                .fake
                .route("GET", "/api/v1/holdings", None, ok(&etf_held()));
            assert_eq!(setup.run().exit, CollectExit::Success);
            assert_eq!(only_summary(&setup)["max_sector_weight"], "91.44");
            let before = written(&setup);
            let mut suspended = super::detail_kr();
            suspended["result"][0]["status"] = json!("SUSPENDED");
            setup
                .fake
                .route("GET", "/api/v1/stocks", None, ok(&suspended));
            for _run in 0_u8..2 {
                assert_kept_with(&setup, &before, "실패 종목 마스터 없음");
                assert!(
                    setup.read("instrument.jsonl").contains("\"069500\""),
                    "{}",
                    setup.read("instrument.jsonl")
                );
            }
            assert_eq!(row_of(&held(&setup), "069500")["sector"], "ETF");
        }

        #[test]
        fn a_failed_dollar_cash_lookup_keeps_a_domestic_account_from_the_last_run() {
            let setup = setup("summary-cash-failed");
            domestic_only(&setup);
            assert_eq!(setup.run().exit, CollectExit::Success);
            let before = written(&setup);
            setup.fake.route(
                "GET",
                "/api/v1/buying-power",
                Some("currency=USD"),
                vec![server_error(); 8],
            );
            assert_kept_with(&setup, &before, "실패 서버 오류");
            assert_eq!(rate_requests(&setup), 0);
        }

        #[test]
        fn a_summary_refused_by_the_record_check_writes_no_holdings_or_snapshots() {
            let setup = setup("summary-refused");
            setup.fake.route(
                "GET",
                RATE_PATH,
                None,
                ok(&json!({"result": {"baseCurrency": "USD", "quoteCurrency": "KRW", "rate": "1351",
                    "midRate": "1350.1234567890123", "basisPoint": "0", "rateChangeType": "UP",
                    "validFrom": "2026-03-25T16:00:00+09:00", "validUntil": "2026-03-26T16:00:00+09:00"}})),
            );
            let empty = [String::new(), String::new(), String::new()];
            assert_kept_with(&setup, &empty, "실패 레코드 거부");
        }
    }
}
