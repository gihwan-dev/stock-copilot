use std::fmt;
use std::future::Future;
use std::sync::{PoisonError, RwLock, RwLockWriteGuard};

use application::{SecretKey, SecretStore, SecretValue, SystemPortError, WriteCompleted};

use crate::env::{CollectEnvVar, EnvSource};

struct Slot {
    key: SecretKey,
    value: SecretValue,
}

pub struct EnvSecretStore {
    memory: RwLock<Vec<Slot>>,
    notion: Option<SecretValue>,
}

impl fmt::Debug for EnvSecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EnvSecretStore(<redacted>)")
    }
}

const ENVIRONMENT_KEYS: [(SecretKey, CollectEnvVar); 2] = [
    (SecretKey::TossClientId, CollectEnvVar::TossClientId),
    (SecretKey::TossClientSecret, CollectEnvVar::TossClientSecret),
];

const FEED_KEYS: [(SecretKey, CollectEnvVar); 2] = [
    (SecretKey::DartApiKey, CollectEnvVar::DartApiKey),
    (SecretKey::FredApiKey, CollectEnvVar::FredApiKey),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretPresence {
    Present,
    Absent,
}

impl EnvSecretStore {
    #[must_use]
    pub fn from_env<E: EnvSource>(env: &E) -> Self {
        Self::loaded(env, ENVIRONMENT_KEYS)
    }

    #[must_use]
    pub fn feeds_from_env<E: EnvSource>(env: &E) -> Self {
        Self::loaded(env, FEED_KEYS)
    }

    fn loaded<E: EnvSource>(env: &E, keys: [(SecretKey, CollectEnvVar); 2]) -> Self {
        let slots = keys
            .into_iter()
            .filter_map(|(key, variable)| {
                env.read(variable).usable().map(|value| Slot { key, value })
            })
            .collect();
        Self {
            memory: RwLock::new(slots),
            notion: None,
        }
    }

    #[must_use]
    pub fn notion_from_env<E: EnvSource>(env: &E) -> Self {
        Self {
            memory: RwLock::new(Vec::new()),
            notion: env.read(CollectEnvVar::NotionToken).usable(),
        }
    }

    #[must_use]
    pub fn notion_token(&self) -> Option<SecretValue> {
        self.notion
            .as_ref()
            .map(|value| SecretValue::new(value.as_exposed_secret().to_vec()))
    }

    #[must_use]
    pub fn presence(&self, key: SecretKey) -> SecretPresence {
        if self.slots().iter().any(|slot| slot.key == key) {
            SecretPresence::Present
        } else {
            SecretPresence::Absent
        }
    }

    fn slots(&self) -> RwLockWriteGuard<'_, Vec<Slot>> {
        match self.memory.write() {
            Ok(guard) => guard,
            Err(poisoned) => PoisonError::into_inner(poisoned),
        }
    }

    fn load_now(&self, key: SecretKey) -> Option<SecretValue> {
        self.slots()
            .iter()
            .find(|slot| slot.key == key)
            .map(|slot| SecretValue::new(slot.value.as_exposed_secret().to_vec()))
    }

    fn store_now(&self, key: SecretKey, value: SecretValue) -> WriteCompleted {
        let mut slots = self.slots();
        slots.retain(|slot| slot.key != key);
        slots.push(Slot { key, value });
        WriteCompleted
    }

    fn remove_now(&self, key: SecretKey) -> WriteCompleted {
        self.slots().retain(|slot| slot.key != key);
        WriteCompleted
    }
}

impl SecretStore for EnvSecretStore {
    fn load(
        &self,
        key: SecretKey,
    ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
        std::future::ready(Ok(self.load_now(key)))
    }

    fn store(
        &self,
        key: SecretKey,
        value: SecretValue,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        std::future::ready(Ok(self.store_now(key, value)))
    }

    fn remove(
        &self,
        key: SecretKey,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        std::future::ready(Ok(self.remove_now(key)))
    }
}
