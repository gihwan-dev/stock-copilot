mod support;
#[cfg(test)]
mod tests {
    use application::{
        Clock, DiagnosticEvent, DiagnosticsSink, EventBus, MarketInfo, ReadEndpoint,
        ResponseMismatch, SecretKey, SecretStore, SecretValue, SystemPortError, WriteCompleted,
    };
    use broker_toss::{
        TokenError, TokenManager, TokenRenewal, TossAccountRead, TossEndpoint, TossHttpClient,
        TossTimestamp,
    };
    use domain::{FxPair, FxRateKind, MasterInstrumentFacts, Timestamp};
    use serde_json::{Value, json};
    use std::future::Future;
    use std::sync::{Arc, LazyLock, OnceLock, RwLock};
    use testkit::ScriptedHttpServer;

    static EVENTS: LazyLock<RwLock<Vec<(ReadEndpoint, ResponseMismatch, String)>>> =
        LazyLock::new(|| RwLock::new(Vec::new()));
    static INSTALLED: OnceLock<()> = OnceLock::new();
    static SERIAL: RwLock<()> = RwLock::new(());

    struct Capture;
    impl DiagnosticsSink for Capture {
        fn record(&self, event: &DiagnosticEvent) {
            if let DiagnosticEvent::ResponseRejected {
                endpoint,
                mismatch,
                detail,
            } = event
            {
                EVENTS.write().expect("events").push((
                    *endpoint,
                    *mismatch,
                    detail.as_str().to_owned(),
                ));
            }
        }
    }

    fn captured_during<T>(
        work: impl FnOnce() -> T,
    ) -> (T, Vec<(ReadEndpoint, ResponseMismatch, String)>) {
        let _serial = match SERIAL.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        INSTALLED.get_or_init(|| {
            let _installed = broker_toss::install_diagnostics(Arc::new(Capture));
        });
        EVENTS.write().expect("events").clear();
        let result = work();
        (result, EVENTS.read().expect("events").clone())
    }

    struct Store;
    impl SecretStore for Store {
        fn load(
            &self,
            key: SecretKey,
        ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
            std::future::ready(Ok(Some(SecretValue::new(match key {
                SecretKey::TossClientId => b"synthetic-id".to_vec(),
                SecretKey::TossClientSecret => b"synthetic-secret".to_vec(),
                SecretKey::TossAccessToken
                | SecretKey::DatabaseEncryptionKey
                | SecretKey::AuditHmacKey
                | SecretKey::DartApiKey
                | SecretKey::FredApiKey => panic!("unexpected key"),
            }))))
        }
        fn store(
            &self,
            _: SecretKey,
            _: SecretValue,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Err(SystemPortError::new(
                application::SystemPort::SecretStore,
                application::SystemFailure::InvalidData,
            )))
        }
        fn remove(
            &self,
            _: SecretKey,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Err(SystemPortError::new(
                application::SystemPort::SecretStore,
                application::SystemFailure::InvalidData,
            )))
        }
    }

    struct Renewal;
    impl TokenRenewal for Renewal {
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

    #[derive(Clone)]
    struct Time(Arc<crate::support::FakeTime>);
    impl Clock for Time {
        fn now(&self) -> Timestamp {
            self.0.now()
        }
    }

    fn response(body: &Value) -> Vec<u8> {
        let text = body.to_string();
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        )
        .into_bytes()
    }

    fn token() -> Vec<u8> {
        response(
            &json!({"access_token":"synthetic-access","token_type":"Bearer","expires_in":3600}),
        )
    }

    fn rate_body() -> Value {
        json!({
            "result": {
                "baseCurrency": "USD",
                "quoteCurrency": "KRW",
                "rate": "1381.7",
                "midRate": "1374.2",
                "basisPoint": "54.58",
                "rateChangeType": "UP",
                "validFrom": "2026-03-25T09:30:00+09:00",
                "validUntil": "2026-03-25T09:31:00+09:00"
            }
        })
    }

    fn adapter(server: &ScriptedHttpServer) -> TossAccountRead<Store, Time, Renewal> {
        let clock = crate::support::time();
        let client = TossHttpClient::new(
            &TossEndpoint::local(server.port()).expect("local"),
            Arc::<crate::support::FakeTime>::clone(&clock),
            Arc::<crate::support::FakeTime>::clone(&clock),
        )
        .expect("client");
        TossAccountRead::new(
            TokenManager::new(
                client,
                Store,
                Time(Arc::<crate::support::FakeTime>::clone(&clock)),
                Renewal,
                Arc::new(EventBus::default()),
            ),
            Time(clock),
            MasterInstrumentFacts::try_new(vec![]).expect("empty"),
        )
    }

    fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    fn at(text: &str) -> Timestamp {
        TossTimestamp::try_from(text).expect("time").into_domain()
    }

    fn rejected_at(asked: &str) -> Vec<(ReadEndpoint, ResponseMismatch, String)> {
        let (outcome, events) = captured_during(|| {
            let server =
                ScriptedHttpServer::start(vec![token(), response(&rate_body())]).expect("server");
            let outcome =
                run(adapter(&server).fx_rate(FxPair::UsdKrw, FxRateKind::Mid, Some(at(asked))));
            server.finish().expect("served");
            outcome
        });
        let _rejected = outcome.expect_err("유효창 밖 시각은 거부한다");
        events
    }

    #[test]
    fn a_rate_whose_window_misses_the_asked_time_leaves_window_and_reason_without_the_rate() {
        let after = rejected_at("2026-03-25T16:00:00+09:00");
        assert_eq!(
            after,
            vec![(
                ReadEndpoint::FxRate,
                ResponseMismatch::Validation,
                String::from(
                    "fx-validity-rejected reason=checked-at-or-after-valid-until basis=date-time-query checked_at=2026-03-25T07:00:00.000000000Z valid_from=2026-03-25T00:30:00.000000000Z valid_until=2026-03-25T00:31:00.000000000Z"
                ),
            )]
        );
        let before = rejected_at("2026-03-25T09:29:59+09:00");
        assert_eq!(before.len(), 1);
        let detail = &before.first().expect("한 줄").2;
        assert!(
            detail.contains("reason=checked-before-valid-from"),
            "{detail}"
        );
        for line in after.iter().chain(&before) {
            assert!(
                !line.2.contains("1381"),
                "환율 값은 남기지 않는다: {}",
                line.2
            );
            assert!(
                !line.2.contains("1374"),
                "환율 값은 남기지 않는다: {}",
                line.2
            );
        }
    }

    #[test]
    fn a_rate_inside_its_window_leaves_no_rejection_line() {
        let (outcome, events) = captured_during(|| {
            let server =
                ScriptedHttpServer::start(vec![token(), response(&rate_body())]).expect("server");
            let outcome = run(adapter(&server).fx_rate(
                FxPair::UsdKrw,
                FxRateKind::Mid,
                Some(at("2026-03-25T09:30:30+09:00")),
            ));
            server.finish().expect("served");
            outcome
        });
        let _rate = outcome.expect("유효창 안 시각");
        assert_eq!(events, Vec::new());
    }
}
