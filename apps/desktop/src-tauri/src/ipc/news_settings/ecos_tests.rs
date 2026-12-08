use std::future::Future;
use std::sync::{Arc, RwLock};

use application::{
    EventBus, KeyCheckOutcome, NewsDataSettings, NewsDataSettingsRepository, OptionalMacroSecret,
    OptionalSecretStore, SecretKey, SecretStore, SecretValue, SystemPortError, WriteCompleted,
};
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};

use super::{
    BoxFuture, KeyProbe, NewsSettingsIpcState, UiKeyCheck, UiKeyCheckResult, UiKeyPresence,
    UiOptionalKey, load_news, recheck_optional_key, store_optional_key,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::error::IpcErrorKind;

const FAKE_ECOS: &str = "fake-ecos-value-0099";
const CHECKED_AT: &str = "2026-12-06T15:10:00+09:00";

fn checked_at() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_796_537_400),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("ts")
}

#[derive(Default)]
struct MemoryNews(RwLock<Option<NewsDataSettings>>);

impl NewsDataSettingsRepository for MemoryNews {
    fn load(
        &self,
    ) -> impl Future<Output = Result<Option<NewsDataSettings>, SystemPortError>> + Send {
        std::future::ready(Ok(self.0.read().expect("lock").clone()))
    }

    fn store(
        &self,
        settings: &NewsDataSettings,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        *self.0.write().expect("lock") = Some(settings.clone());
        std::future::ready(Ok(WriteCompleted))
    }
}

#[derive(Default)]
struct MemoryAllSecrets {
    base: RwLock<Vec<(SecretKey, Vec<u8>)>>,
    ecos: RwLock<Option<Vec<u8>>>,
}

impl SecretStore for MemoryAllSecrets {
    fn load(
        &self,
        key: SecretKey,
    ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
        let found = self
            .base
            .read()
            .expect("lock")
            .iter()
            .find(|(stored, _)| *stored == key)
            .map(|(_, bytes)| SecretValue::new(bytes.clone()));
        std::future::ready(Ok(found))
    }

    fn store(
        &self,
        key: SecretKey,
        value: SecretValue,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let mut guard = self.base.write().expect("lock");
        guard.retain(|(existing, _)| *existing != key);
        guard.push((key, value.as_exposed_secret().to_vec()));
        std::future::ready(Ok(WriteCompleted))
    }

    fn remove(
        &self,
        key: SecretKey,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        self.base
            .write()
            .expect("lock")
            .retain(|(existing, _)| *existing != key);
        std::future::ready(Ok(WriteCompleted))
    }
}

impl OptionalSecretStore for MemoryAllSecrets {
    fn load_optional(
        &self,
        key: OptionalMacroSecret,
    ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
        let OptionalMacroSecret::BokEcosApiKey = key;
        let found = self
            .ecos
            .read()
            .expect("lock")
            .clone()
            .map(SecretValue::new);
        std::future::ready(Ok(found))
    }

    fn store_optional(
        &self,
        key: OptionalMacroSecret,
        value: SecretValue,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let OptionalMacroSecret::BokEcosApiKey = key;
        *self.ecos.write().expect("lock") = Some(value.as_exposed_secret().to_vec());
        std::future::ready(Ok(WriteCompleted))
    }

    fn remove_optional(
        &self,
        key: OptionalMacroSecret,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let OptionalMacroSecret::BokEcosApiKey = key;
        *self.ecos.write().expect("lock") = None;
        std::future::ready(Ok(WriteCompleted))
    }
}

struct EcosProbe {
    outcomes: RwLock<Vec<KeyCheckOutcome>>,
    seen_ecos: RwLock<Vec<Vec<u8>>>,
}

impl EcosProbe {
    fn new(outcomes: &[KeyCheckOutcome]) -> Arc<Self> {
        Arc::new(Self {
            outcomes: RwLock::new(outcomes.iter().rev().copied().collect()),
            seen_ecos: RwLock::new(Vec::new()),
        })
    }
}

impl KeyProbe for EcosProbe {
    fn check(&self, _key: SecretKey, _value: SecretValue) -> BoxFuture<'_, KeyCheckOutcome> {
        Box::pin(std::future::ready(KeyCheckOutcome::Confirmed))
    }

    fn check_ecos(&self, value: SecretValue) -> BoxFuture<'_, KeyCheckOutcome> {
        self.seen_ecos
            .write()
            .expect("lock")
            .push(value.as_exposed_secret().to_vec());
        let outcome = self.outcomes.write().expect("lock").pop().expect("outcome");
        Box::pin(std::future::ready(outcome))
    }

    fn now(&self) -> Timestamp {
        checked_at()
    }
}

fn fixture(outcomes: &[KeyCheckOutcome]) -> (NewsSettingsIpcState, Arc<EcosProbe>) {
    let secrets = Arc::new(MemoryAllSecrets::default());
    let events = Arc::new(EventBus::default());
    let probe = EcosProbe::new(outcomes);
    let state = NewsSettingsIpcState::new(
        Arc::new(MemoryNews::default()),
        Arc::clone(&secrets),
        Arc::clone(&events),
    )
    .with_ecos_secrets(Arc::clone(&secrets), events)
    .with_key_probe(Arc::<EcosProbe>::clone(&probe));
    (state, probe)
}

#[test]
fn ecos_optional_key_saves_and_refuses_blank_secret() {
    let (state, probe) = fixture(&[]);
    let names = InstrumentDirectory::default();
    let initial = tauri::async_runtime::block_on(load_news(&state, &names)).expect("initial");
    assert_eq!(initial.keys.ecos, UiKeyPresence::Unset);
    assert_eq!(initial.checks.expect("checks").ecos, None);
    let blank = tauri::async_runtime::block_on(store_optional_key(
        &state,
        &names,
        UiOptionalKey::Ecos,
        "   ",
    ))
    .expect_err("blank");
    assert_eq!(blank.kind, IpcErrorKind::UserFixable);
    let saved = tauri::async_runtime::block_on(store_optional_key(
        &state,
        &names,
        UiOptionalKey::Ecos,
        &format!("  {FAKE_ECOS}\n"),
    ))
    .expect("save ecos");
    assert_eq!(
        (saved.keys.dart, saved.keys.fred, saved.keys.ecos),
        (
            UiKeyPresence::Unset,
            UiKeyPresence::Unset,
            UiKeyPresence::Set
        )
    );
    assert!(probe.seen_ecos.read().expect("lock").is_empty());
}

#[test]
fn ecos_optional_key_checks_and_clears_stale_result_independently() {
    let (state, probe) = fixture(&[KeyCheckOutcome::Confirmed, KeyCheckOutcome::KeyRejected]);
    let names = InstrumentDirectory::default();
    let _saved = tauri::async_runtime::block_on(store_optional_key(
        &state,
        &names,
        UiOptionalKey::Ecos,
        &format!("  {FAKE_ECOS}\n"),
    ))
    .expect("save ecos");
    let checked =
        tauri::async_runtime::block_on(recheck_optional_key(&state, &names, UiOptionalKey::Ecos))
            .expect("check ecos");
    assert!(
        !serde_json::to_string(&checked)
            .expect("json")
            .contains(FAKE_ECOS)
    );
    let checks = checked.checks.expect("checks");
    assert_eq!(
        checks.ecos,
        Some(UiKeyCheck {
            result: UiKeyCheckResult::Confirmed,
            checked_at: CHECKED_AT.to_owned(),
        })
    );
    assert_eq!((checks.dart, checks.fred), (None, None));
    assert_eq!(
        *probe.seen_ecos.read().expect("lock"),
        vec![FAKE_ECOS.as_bytes().to_vec()]
    );
    let replaced = tauri::async_runtime::block_on(store_optional_key(
        &state,
        &names,
        UiOptionalKey::Ecos,
        "ecos-next-key",
    ))
    .expect("replace");
    assert_eq!(replaced.checks.expect("checks").ecos, None);
    let rejected =
        tauri::async_runtime::block_on(recheck_optional_key(&state, &names, UiOptionalKey::Ecos))
            .expect("recheck");
    assert_eq!(
        rejected.checks.expect("checks").ecos,
        Some(UiKeyCheck {
            result: UiKeyCheckResult::KeyRejected,
            checked_at: CHECKED_AT.to_owned(),
        })
    );
}
