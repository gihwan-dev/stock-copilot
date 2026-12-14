#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Waker};
    use std::time::Duration;

    use application::{
        BrokerRead, Clock, EventBus, SecretKey, SecretStore, SecretValue, WriteCompleted,
    };
    use broker_toss::{
        RequestWait, TokenError, TokenManager, TokenRenewal, TossAccountRead, TossEndpoint,
        TossHttpClient,
    };
    use domain::{MasterInstrumentFacts, Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
    use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
    use stock_collect::secret_store::EnvSecretStore;

    const ID_MARKER: &str = "qzxjMARKERtossid0001vkwp";
    const SECRET_MARKER: &str = "hgfdMARKERtosssecret00002mnbv";

    const UNKNOWN_KEYS: [SecretKey; 5] = [
        SecretKey::TossAccessToken,
        SecretKey::DatabaseEncryptionKey,
        SecretKey::AuditHmacKey,
        SecretKey::DartApiKey,
        SecretKey::FredApiKey,
    ];

    struct FakeEnv {
        id: Option<&'static str>,
        secret: Option<&'static str>,
        reads: [AtomicUsize; 5],
    }

    impl FakeEnv {
        const fn new(id: Option<&'static str>, secret: Option<&'static str>) -> Self {
            Self {
                id,
                secret,
                reads: [
                    AtomicUsize::new(0),
                    AtomicUsize::new(0),
                    AtomicUsize::new(0),
                    AtomicUsize::new(0),
                    AtomicUsize::new(0),
                ],
            }
        }

        fn reads(&self) -> [usize; 5] {
            [0, 1, 2, 3, 4].map(|index| self.reads.get(index).expect("slot").load(Ordering::SeqCst))
        }
    }

    const fn slot(variable: CollectEnvVar) -> usize {
        match variable {
            CollectEnvVar::TossClientId => 0,
            CollectEnvVar::TossClientSecret => 1,
            CollectEnvVar::DartApiKey => 2,
            CollectEnvVar::FredApiKey => 3,
            CollectEnvVar::NotionToken => 4,
        }
    }

    impl EnvSource for FakeEnv {
        fn read(&self, variable: CollectEnvVar) -> EnvReading {
            self.reads
                .get(slot(variable))
                .expect("slot")
                .fetch_add(1, Ordering::SeqCst);
            let value = match variable {
                CollectEnvVar::TossClientId => self.id,
                CollectEnvVar::TossClientSecret => self.secret,
                CollectEnvVar::DartApiKey
                | CollectEnvVar::FredApiKey
                | CollectEnvVar::NotionToken => Some("other-value"),
            };
            value.map_or(EnvReading::Unset, |text| {
                EnvReading::Set(SecretValue::new(text.as_bytes().to_vec()))
            })
        }
    }

    fn ready<T>(pending: impl Future<Output = T>) -> T {
        let mut pinned = std::pin::pin!(pending);
        let mut context = Context::from_waker(Waker::noop());
        match pinned.as_mut().poll(&mut context) {
            Poll::Ready(value) => Some(value),
            Poll::Pending => None,
        }
        .expect("secret store futures complete immediately")
    }

    fn loaded(store: &EnvSecretStore, key: SecretKey) -> Option<Vec<u8>> {
        ready(store.load(key))
            .expect("load")
            .map(|value| value.as_exposed_secret().to_vec())
    }

    fn full() -> EnvSecretStore {
        EnvSecretStore::from_env(&FakeEnv::new(Some(ID_MARKER), Some(SECRET_MARKER)))
    }

    #[test]
    fn load_returns_toss_client_credentials_from_the_environment() {
        let store = full();
        assert_eq!(
            loaded(&store, SecretKey::TossClientId),
            Some(ID_MARKER.as_bytes().to_vec())
        );
        assert_eq!(
            loaded(&store, SecretKey::TossClientSecret),
            Some(SECRET_MARKER.as_bytes().to_vec())
        );
        assert_eq!(
            loaded(&store, SecretKey::TossClientId),
            Some(ID_MARKER.as_bytes().to_vec())
        );
    }

    #[test]
    fn environment_is_read_once_at_construction_and_only_for_toss_credentials() {
        let env = FakeEnv::new(Some(ID_MARKER), Some(SECRET_MARKER));
        let store = EnvSecretStore::from_env(&env);
        assert_eq!(env.reads(), [1, 1, 0, 0, 0]);
        for _ in 0_u8..3 {
            assert_eq!(
                loaded(&store, SecretKey::TossClientId),
                Some(ID_MARKER.as_bytes().to_vec())
            );
            assert_eq!(
                loaded(&store, SecretKey::TossClientSecret),
                Some(SECRET_MARKER.as_bytes().to_vec())
            );
            for key in UNKNOWN_KEYS {
                assert_eq!(loaded(&store, key), None);
            }
        }
        assert_eq!(env.reads(), [1, 1, 0, 0, 0]);
    }

    #[test]
    fn unset_and_blank_environment_values_load_as_none() {
        for (id, secret) in [
            (None, None),
            (Some(""), Some("   ")),
            (Some("\t\n"), Some("\u{3000}")),
        ] {
            let store = EnvSecretStore::from_env(&FakeEnv::new(id, secret));
            assert_eq!(loaded(&store, SecretKey::TossClientId), None, "{id:?}");
            assert_eq!(
                loaded(&store, SecretKey::TossClientSecret),
                None,
                "{secret:?}"
            );
        }
    }

    #[test]
    fn unknown_keys_load_as_none() {
        let store = full();
        for key in UNKNOWN_KEYS {
            assert_eq!(loaded(&store, key), None, "{key:?}");
        }
    }

    #[test]
    fn store_and_remove_keep_values_in_memory_only() {
        let store = full();
        let written = ready(store.store(
            SecretKey::TossAccessToken,
            SecretValue::new(b"issued-token-a".to_vec()),
        ));
        assert_eq!(written.expect("store"), WriteCompleted);
        assert_eq!(
            loaded(&store, SecretKey::TossAccessToken),
            Some(b"issued-token-a".to_vec())
        );
        assert_eq!(
            ready(store.store(
                SecretKey::TossAccessToken,
                SecretValue::new(b"issued-token-b".to_vec()),
            ))
            .expect("overwrite"),
            WriteCompleted
        );
        assert_eq!(
            loaded(&store, SecretKey::TossAccessToken),
            Some(b"issued-token-b".to_vec())
        );
        assert_eq!(
            ready(store.remove(SecretKey::TossAccessToken)).expect("remove"),
            WriteCompleted
        );
        assert_eq!(loaded(&store, SecretKey::TossAccessToken), None);
        assert_eq!(
            ready(store.remove(SecretKey::TossAccessToken)).expect("remove twice"),
            WriteCompleted
        );
        let other = full();
        assert_eq!(
            ready(store.store(
                SecretKey::TossAccessToken,
                SecretValue::new(b"issued-token-c".to_vec()),
            ))
            .expect("store again"),
            WriteCompleted
        );
        assert_eq!(loaded(&other, SecretKey::TossAccessToken), None);
    }

    #[test]
    fn removing_and_replacing_credentials_affects_only_memory() {
        let store = full();
        assert_eq!(
            ready(store.remove(SecretKey::TossClientSecret)).expect("remove"),
            WriteCompleted
        );
        assert_eq!(loaded(&store, SecretKey::TossClientSecret), None);
        assert_eq!(
            loaded(&store, SecretKey::TossClientId),
            Some(ID_MARKER.as_bytes().to_vec())
        );
        assert_eq!(
            ready(store.store(
                SecretKey::TossClientId,
                SecretValue::new(b"replaced".to_vec()),
            ))
            .expect("store"),
            WriteCompleted
        );
        assert_eq!(
            loaded(&store, SecretKey::TossClientId),
            Some(b"replaced".to_vec())
        );
        assert_eq!(
            loaded(&full(), SecretKey::TossClientSecret),
            Some(SECRET_MARKER.as_bytes().to_vec())
        );
    }

    #[test]
    fn debug_output_hides_values() {
        let store = full();
        assert_eq!(
            ready(store.store(
                SecretKey::TossAccessToken,
                SecretValue::new(b"issued-token-zz".to_vec()),
            ))
            .expect("store"),
            WriteCompleted
        );
        let shown = format!("{store:?}");
        for marker in [ID_MARKER, SECRET_MARKER, "issued-token-zz", "qzxj", "mnbv"] {
            assert!(!shown.contains(marker), "{shown}");
        }
        let other = EnvSecretStore::from_env(&FakeEnv::new(Some("a"), Some("b")));
        assert_eq!(shown, format!("{other:?}"));
        let reading = EnvReading::Set(SecretValue::new(ID_MARKER.as_bytes().to_vec()));
        assert!(!format!("{reading:?}").contains(ID_MARKER));
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_parts(
                UnixSeconds::new(1_800_000_000),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("time")
        }
    }

    struct NoWait;

    impl RequestWait for NoWait {
        fn wait(&self, _: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(std::future::ready(()))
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

    fn requires_broker_read<Reader: BrokerRead>(reader: &Reader) -> &Reader {
        reader
    }

    #[test]
    fn env_secret_store_plugs_into_toss_account_read() {
        let client = TossHttpClient::new(
            &TossEndpoint::local(9).expect("loopback endpoint"),
            Arc::new(FixedClock),
            Arc::new(NoWait),
        )
        .expect("client");
        let reader: TossAccountRead<EnvSecretStore, FixedClock, NoRenewal> = TossAccountRead::new(
            TokenManager::new(
                client,
                full(),
                FixedClock,
                NoRenewal,
                Arc::new(EventBus::default()),
            ),
            FixedClock,
            MasterInstrumentFacts::try_new(Vec::new()).expect("facts"),
        );
        let shown = format!("{:?}", requires_broker_read(&reader));
        assert!(!shown.contains(ID_MARKER));
        assert!(!shown.contains(SECRET_MARKER));
    }
}
