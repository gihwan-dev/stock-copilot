mod support;

#[cfg(test)]
mod tests {
    use application::{
        BrokerRead, Clock, DiagnosticEvent, DiagnosticsSink, EventBus, ParseDropDiagnosis,
        ParseDropReason, ParseDropSource, ParseDropStage, SecretKey, SecretStore, SecretValue,
        SystemPortError, WriteCompleted,
    };
    use broker_toss::{
        TokenError, TokenManager, TokenRenewal, TossAccountRead, TossEndpoint, TossHttpClient,
    };
    use domain::{
        AccountId, CommonShare, Currency, DisplayInstrumentName, InstrumentId, KoreanMasterDetail,
        LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentFacts,
        MasterInstrumentRow, MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds, Symbol,
        TimeInterval, Timestamp, TradingSuspension, UnixSeconds,
    };
    use serde_json::{Value, json};
    use std::future::Future;
    use std::sync::{Arc, LazyLock, OnceLock, RwLock};
    use testkit::ScriptedHttpServer;

    static DROPS: LazyLock<RwLock<Vec<ParseDropDiagnosis>>> =
        LazyLock::new(|| RwLock::new(Vec::new()));
    static INSTALLED: OnceLock<()> = OnceLock::new();

    struct Capture;
    impl DiagnosticsSink for Capture {
        fn record(&self, event: &DiagnosticEvent) {
            if let DiagnosticEvent::ParseDrop(diagnosis) = event {
                DROPS.write().expect("drops").push(diagnosis.clone());
            }
        }
    }

    fn install_capture() {
        INSTALLED.get_or_init(|| {
            let _installed = broker_toss::install_diagnostics(Arc::new(Capture));
        });
        DROPS.write().expect("clear").clear();
    }

    struct Store;
    impl SecretStore for Store {
        fn load(
            &self,
            key: SecretKey,
        ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
            let value = match key {
                SecretKey::TossClientId => Some(SecretValue::new(b"id-1".to_vec())),
                SecretKey::TossClientSecret => Some(SecretValue::new(b"secret-1".to_vec())),
                SecretKey::TossAccessToken
                | SecretKey::DatabaseEncryptionKey
                | SecretKey::AuditHmacKey
                | SecretKey::DartApiKey
                | SecretKey::FredApiKey => None,
            };
            std::future::ready(Ok(value))
        }

        fn store(
            &self,
            _key: SecretKey,
            _value: SecretValue,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Ok(WriteCompleted))
        }

        fn remove(
            &self,
            _key: SecretKey,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Ok(WriteCompleted))
        }
    }

    struct Renewal;
    impl TokenRenewal for Renewal {
        fn close(&self) -> impl Future<Output = Result<(), TokenError>> + Send {
            std::future::ready(Ok(()))
        }
        fn reconnect(
            &self,
            _token: &SecretValue,
        ) -> impl Future<Output = Result<(), TokenError>> + Send {
            std::future::ready(Ok(()))
        }
        fn resubscribe(&self) -> impl Future<Output = Result<(), TokenError>> + Send {
            std::future::ready(Ok(()))
        }
        fn reconcile_orders(
            &self,
            _token: &SecretValue,
        ) -> impl Future<Output = Result<(), TokenError>> + Send {
            std::future::ready(Ok(()))
        }
    }

    #[derive(Clone)]
    struct Time(Arc<crate::support::FakeTime>);
    impl Clock for Time {
        fn now(&self) -> Timestamp {
            self.0.now()
        }
    }

    fn ts(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("ts")
    }

    fn ok_json(body: &Value) -> Vec<u8> {
        let text = body.to_string();
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        )
        .into_bytes()
    }

    fn token_reply() -> Vec<u8> {
        ok_json(&json!({
            "access_token": "tok-1",
            "token_type": "Bearer",
            "expires_in": 3600
        }))
    }

    fn samsung_master(observed_at: Timestamp) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new("005930").expect("심볼"),
            instrument_id: InstrumentId::try_new("kr-005930").expect("식별자"),
            name: DisplayInstrumentName::try_new("삼성전자").expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Common,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at,
        })
        .expect("마스터")
    }

    fn make_reader(
        server: &ScriptedHttpServer,
        master: MasterInstrument,
    ) -> (TossAccountRead<Store, Time, Renewal>, Timestamp) {
        let clock = crate::support::time();
        let now = clock.now();
        let http = TossHttpClient::new(
            &TossEndpoint::local(server.port()).expect("local"),
            Arc::<crate::support::FakeTime>::clone(&clock),
            Arc::<crate::support::FakeTime>::clone(&clock),
        )
        .expect("http");
        let tokens = TokenManager::new(
            http,
            Store,
            Time(Arc::<crate::support::FakeTime>::clone(&clock)),
            Renewal,
            Arc::new(EventBus::default()),
        );
        let facts = MasterInstrumentFacts::try_new(vec![master]).expect("facts");
        (TossAccountRead::new(tokens, Time(clock), facts), now)
    }

    fn candle_reply_fixture(valid_iso: &str) -> Vec<u8> {
        ok_json(&json!({
            "result": {
                "candles": [
                    {
                        "timestamp": valid_iso,
                        "openPrice": "70000",
                        "highPrice": "71000",
                        "lowPrice": "69500",
                        "closePrice": "70500",
                        "volume": "100000",
                        "currency": "KRW"
                    },
                    {
                        "timestamp": "2099-01-01T00:00:00Z",
                        "openPrice": "70000",
                        "highPrice": "71000",
                        "lowPrice": "69500",
                        "closePrice": "70500",
                        "volume": "100000",
                        "currency": "KRW"
                    }
                ],
                "nextBefore": null
            },
            "error": null
        }))
    }

    fn open_orders_reply_fixture(valid_iso: &str) -> Vec<u8> {
        ok_json(&json!({
            "result": {
                "orders": [
                    {
                        "orderId": "ord-good-1",
                        "symbol": "005930",
                        "side": "BUY",
                        "orderType": "LIMIT",
                        "timeInForce": "DAY",
                        "status": "PENDING",
                        "price": "70000",
                        "quantity": "10",
                        "orderAmount": null,
                        "currency": "KRW",
                        "orderedAt": valid_iso,
                        "canceledAt": null,
                        "execution": {
                            "filledQuantity": "0",
                            "averageFilledPrice": null,
                            "filledAmount": null,
                            "commission": null,
                            "tax": null,
                            "filledAt": null,
                            "settlementDate": null
                        }
                    },
                    {
                        "orderId": "ord-broken-schema"
                    }
                ],
                "hasNext": false,
                "nextCursor": null
            },
            "error": null
        }))
    }

    fn recent_iso_day(clock_now: Timestamp, days_ago: i64) -> String {
        let valid_day_unix = clock_now
            .utc_seconds()
            .as_i64()
            .div_euclid(86_400_i64)
            .saturating_sub(days_ago)
            .saturating_mul(86_400_i64);
        let valid_dt = time::OffsetDateTime::from_unix_timestamp(valid_day_unix).expect("dt");
        format!(
            "{:04}-{:02}-{:02}T00:00:00Z",
            valid_dt.year(),
            u8::from(valid_dt.month()),
            valid_dt.day()
        )
    }

    #[test]
    fn skipped_candle_history_and_malformed_open_order_rows_emit_parse_drops() {
        install_capture();
        let clock_now = crate::support::time().now();
        let valid_iso = recent_iso_day(clock_now, 5_i64);
        let master = samsung_master(clock_now);
        let quote = master.quote_instrument().expect("quote");
        let server = ScriptedHttpServer::start(vec![
            token_reply(),
            candle_reply_fixture(&valid_iso),
            open_orders_reply_fixture(&valid_iso),
        ])
        .expect("server");
        let (reader, now) = make_reader(&server, master);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        rt.block_on(async {
            let start = ts(now
                .utc_seconds()
                .as_i64()
                .saturating_sub(30_i64.saturating_mul(86_400_i64)));
            let window = TimeInterval::try_new(start, now).expect("window");
            let history = reader
                .history_daily_candles(&quote, window)
                .await
                .expect("history");
            assert_eq!(history.len(), 1_usize);
            let open = reader
                .open_orders(&AccountId::new(101))
                .await
                .expect("open orders");
            assert_eq!(open.orders().len(), 1_usize);
        });
        let drops = DROPS.read().expect("drops").clone();
        assert!(drops.iter().any(|drop| {
            drop.source == ParseDropSource::TossBroker
                && drop.stage == ParseDropStage::MarketCandles
                && drop.reason == ParseDropReason::InvalidRowTimestamp
                && *drop.dropped.as_u32() == 1_u32
                && *drop.kept.as_u32() == 1_u32
        }));
        assert!(drops.iter().any(|drop| {
            drop.source == ParseDropSource::TossBroker
                && drop.stage == ParseDropStage::Orders
                && drop.reason == ParseDropReason::MissingRequiredField
                && *drop.dropped.as_u32() == 1_u32
                && *drop.kept.as_u32() == 1_u32
        }));
    }

    fn closed_order_row(order_id: &str, valid_iso: &str) -> Value {
        json!({
            "orderId": order_id,
            "symbol": "005930",
            "side": "BUY",
            "orderType": "LIMIT",
            "timeInForce": "DAY",
            "status": "FILLED",
            "price": "70000",
            "quantity": "10",
            "orderAmount": null,
            "currency": "KRW",
            "orderedAt": valid_iso,
            "canceledAt": null,
            "execution": {
                "filledQuantity": "10",
                "averageFilledPrice": "70000",
                "filledAmount": "700000",
                "commission": null,
                "tax": null,
                "filledAt": valid_iso,
                "settlementDate": null
            }
        })
    }

    #[test]
    fn paginated_closed_order_duplicates_do_not_emit_parse_drops() {
        install_capture();
        let clock_now = crate::support::time().now();
        let valid_iso = recent_iso_day(clock_now, 2_i64);
        let page1 = ok_json(&json!({
            "result": {
                "orders": [closed_order_row("ord-dup-1", &valid_iso)],
                "hasNext": true,
                "nextCursor": "cursor-page-2"
            },
            "error": null
        }));
        let page2 = ok_json(&json!({
            "result": {
                "orders": [
                    closed_order_row("ord-dup-1", &valid_iso),
                    closed_order_row("ord-unique-2", &valid_iso)
                ],
                "hasNext": false,
                "nextCursor": null
            },
            "error": null
        }));
        let master = samsung_master(clock_now);
        let server = ScriptedHttpServer::start(vec![token_reply(), page1, page2]).expect("server");
        let (reader, now) = make_reader(&server, master);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        rt.block_on(async {
            let start = ts(now
                .utc_seconds()
                .as_i64()
                .saturating_sub(7_i64.saturating_mul(86_400_i64)));
            let window = TimeInterval::try_new(start, now).expect("window");
            let closed = reader
                .closed_orders(&AccountId::new(101), window)
                .await
                .expect("closed orders");
            assert_eq!(closed.orders().orders().len(), 2_usize);
        });
        let drops = DROPS.read().expect("drops");
        assert_eq!(
            drops
                .iter()
                .filter(|drop| drop.detail.as_str().starts_with("closed-orders-dropped"))
                .count(),
            0_usize
        );
    }
}
