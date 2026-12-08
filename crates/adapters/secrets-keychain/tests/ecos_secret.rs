#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::sync::RwLock;
    use std::task::{Context, Poll, Waker};

    use application::{
        OptionalMacroSecret, OptionalSecretStore, SecretKey, SecretStore, SecretValue,
        SystemFailure, SystemPort, WriteCompleted,
    };
    use secrets_keychain::{
        KeychainBackend, KeychainFailure, KeychainItem, KeychainProfile, KeychainSecretStore,
    };

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut pinned = Box::pin(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("ready immediately"),
        }
    }

    #[derive(Default)]
    struct MemoryBackend {
        items: RwLock<BTreeMap<String, Vec<u8>>>,
        fail_with: RwLock<Option<KeychainFailure>>,
    }

    impl MemoryBackend {
        fn set_failure(&self, failure: Option<KeychainFailure>) {
            *self.fail_with.write().expect("lock") = failure;
        }

        fn failure(&self) -> Result<(), KeychainFailure> {
            let current = *self
                .fail_with
                .read()
                .map_err(|_poison| KeychainFailure::Unavailable)?;
            match current {
                Some(failure) => Err(failure),
                None => Ok(()),
            }
        }

        fn account_keys(&self) -> Vec<String> {
            self.items.read().expect("lock").keys().cloned().collect()
        }
    }

    impl KeychainBackend for MemoryBackend {
        fn read(&self, item: &KeychainItem) -> Result<Option<Vec<u8>>, KeychainFailure> {
            self.failure()?;
            let guard = self
                .items
                .read()
                .map_err(|_poison| KeychainFailure::Unavailable)?;
            Ok(guard.get(item.account()).cloned())
        }

        fn write(&self, item: &KeychainItem, value: &[u8]) -> Result<(), KeychainFailure> {
            self.failure()?;
            let mut guard = self
                .items
                .write()
                .map_err(|_poison| KeychainFailure::Unavailable)?;
            let _prev = guard.insert(item.account().to_owned(), value.to_vec());
            Ok(())
        }

        fn delete(&self, item: &KeychainItem) -> Result<(), KeychainFailure> {
            self.failure()?;
            let mut guard = self
                .items
                .write()
                .map_err(|_poison| KeychainFailure::Unavailable)?;
            let _removed = guard.remove(item.account());
            Ok(())
        }
    }

    #[test]
    fn ecos_optional_secret_round_trips_in_dedicated_keychain_account() {
        let store =
            KeychainSecretStore::new(KeychainProfile::development(), MemoryBackend::default());
        block_on(async {
            let empty = store
                .load_optional(OptionalMacroSecret::BokEcosApiKey)
                .await
                .expect("empty");
            assert!(empty.is_none());
            let fred = SecretValue::new(b"fred-val".to_vec());
            let ecos = SecretValue::new(b"ecos-val".to_vec());
            assert_eq!(
                store
                    .store(SecretKey::FredApiKey, fred)
                    .await
                    .expect("fred"),
                WriteCompleted
            );
            assert_eq!(
                store
                    .store_optional(OptionalMacroSecret::BokEcosApiKey, ecos)
                    .await
                    .expect("ecos"),
                WriteCompleted
            );
            let loaded = store
                .load_optional(OptionalMacroSecret::BokEcosApiKey)
                .await
                .expect("load")
                .expect("present");
            assert_eq!(loaded.as_exposed_secret(), b"ecos-val");
            assert_eq!(
                store.backend().account_keys(),
                vec![
                    String::from("bok.ecos-api-key"),
                    String::from("fred.api-key")
                ]
            );
            assert_eq!(
                store
                    .remove_optional(OptionalMacroSecret::BokEcosApiKey)
                    .await
                    .expect("remove"),
                WriteCompleted
            );
            assert!(
                store
                    .load_optional(OptionalMacroSecret::BokEcosApiKey)
                    .await
                    .expect("removed")
                    .is_none()
            );
            assert!(
                store
                    .load(SecretKey::FredApiKey)
                    .await
                    .expect("fred intact")
                    .is_some()
            );
        });
    }

    #[test]
    fn ecos_optional_secret_maps_keychain_failures() {
        let store =
            KeychainSecretStore::new(KeychainProfile::development(), MemoryBackend::default());
        store.backend().set_failure(Some(KeychainFailure::Denied));
        let error =
            block_on(store.load_optional(OptionalMacroSecret::BokEcosApiKey)).expect_err("denied");
        assert_eq!(error.port(), SystemPort::SecretStore);
        assert_eq!(error.failure(), SystemFailure::PermissionDenied);
    }
}
