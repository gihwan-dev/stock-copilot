use std::fs;
use std::future::Future;
use std::path::Path;
use std::sync::{Arc, RwLock};

use application::{
    EventBus, KeyCheckOutcome, NewsDataSettings, NewsDataSettingsRepository, SecretKey,
    SecretStore, SecretValue, SystemPortError, WriteCompleted,
};
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};

use super::{
    BoxFuture, KeyProbe, NewsSettingsIpcState, UiKeyCheck, UiKeyCheckResult, UiKeyPresence,
    UiOptionalKey, load_news, recheck_optional_key, store_optional_key,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::error::IpcErrorKind;

const FAKE_DART: &str = "fake-dart-value-0001";
const FAKE_FRED: &str = "fake-fred-value-0002";
const CHECKED_AT: &str = "2026-12-06T15:10:00+09:00";

fn checked_at() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_796_537_400),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

#[derive(Default)]
struct MemoryNews(RwLock<Option<NewsDataSettings>>);

impl NewsDataSettingsRepository for MemoryNews {
    fn load(
        &self,
    ) -> impl Future<Output = Result<Option<NewsDataSettings>, SystemPortError>> + Send {
        std::future::ready(Ok(self.0.read().expect("잠금").clone()))
    }

    fn store(
        &self,
        settings: &NewsDataSettings,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        *self.0.write().expect("잠금") = Some(settings.clone());
        std::future::ready(Ok(WriteCompleted))
    }
}

#[derive(Default)]
struct ValueSecrets(RwLock<Vec<(SecretKey, Vec<u8>)>>);

impl SecretStore for ValueSecrets {
    fn load(
        &self,
        key: SecretKey,
    ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send {
        let found = self
            .0
            .read()
            .expect("잠금")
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
        let mut stored = self.0.write().expect("잠금");
        stored.retain(|(existing, _)| *existing != key);
        stored.push((key, value.as_exposed_secret().to_vec()));
        std::future::ready(Ok(WriteCompleted))
    }

    fn remove(
        &self,
        key: SecretKey,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        self.0
            .write()
            .expect("잠금")
            .retain(|(existing, _)| *existing != key);
        std::future::ready(Ok(WriteCompleted))
    }
}

struct ScriptedProbe {
    outcomes: RwLock<Vec<KeyCheckOutcome>>,
    seen: RwLock<Vec<(SecretKey, Vec<u8>)>>,
}

impl ScriptedProbe {
    fn new(outcomes: &[KeyCheckOutcome]) -> Arc<Self> {
        Arc::new(Self {
            outcomes: RwLock::new(outcomes.iter().rev().copied().collect()),
            seen: RwLock::new(Vec::new()),
        })
    }

    fn seen(&self) -> Vec<(SecretKey, Vec<u8>)> {
        self.seen.read().expect("잠금").clone()
    }
}

impl KeyProbe for ScriptedProbe {
    fn check(&self, key: SecretKey, value: SecretValue) -> BoxFuture<'_, KeyCheckOutcome> {
        self.seen
            .write()
            .expect("잠금")
            .push((key, value.as_exposed_secret().to_vec()));
        let outcome = self
            .outcomes
            .write()
            .expect("잠금")
            .pop()
            .expect("준비한 결과");
        Box::pin(std::future::ready(outcome))
    }

    fn now(&self) -> Timestamp {
        checked_at()
    }
}

fn probed(probe: Arc<ScriptedProbe>) -> NewsSettingsIpcState {
    NewsSettingsIpcState::new(
        Arc::new(MemoryNews::default()),
        Arc::new(ValueSecrets::default()),
        Arc::new(EventBus::default()),
    )
    .with_key_probe(probe)
}

fn check(result: UiKeyCheckResult) -> UiKeyCheck {
    UiKeyCheck {
        result,
        checked_at: CHECKED_AT.to_owned(),
    }
}

#[test]
fn saving_both_keys_one_after_another_stores_both_at_once_and_checks_nothing_yet() {
    let probe = ScriptedProbe::new(&[]);
    let news = probed(Arc::clone(&probe));
    let names = InstrumentDirectory::default();
    let first = tauri::async_runtime::block_on(store_optional_key(
        &news,
        &names,
        UiOptionalKey::Dart,
        &format!(" {FAKE_DART}\n"),
    ))
    .expect("DART");
    assert_eq!(first.keys.dart, UiKeyPresence::Set);
    assert_eq!(first.keys.fred, UiKeyPresence::Unset);
    let second = tauri::async_runtime::block_on(store_optional_key(
        &news,
        &names,
        UiOptionalKey::Fred,
        FAKE_FRED,
    ))
    .expect("FRED");
    assert_eq!(second.keys.dart, UiKeyPresence::Set);
    assert_eq!(second.keys.fred, UiKeyPresence::Set);
    let checks = second.checks.expect("확인 칸");
    assert_eq!((checks.dart, checks.fred), (None, None));
    assert_eq!(
        probe.seen(),
        Vec::new(),
        "저장은 연결 확인을 기다리지 않는다"
    );
}

#[test]
fn each_check_uses_the_trimmed_stored_key_and_replaces_only_that_key_result() {
    let probe = ScriptedProbe::new(&[
        KeyCheckOutcome::Confirmed,
        KeyCheckOutcome::KeyRejected,
        KeyCheckOutcome::QuotaExceeded,
    ]);
    let news = probed(Arc::clone(&probe));
    let names = InstrumentDirectory::default();
    let _saved = tauri::async_runtime::block_on(store_optional_key(
        &news,
        &names,
        UiOptionalKey::Dart,
        &format!(" {FAKE_DART}\n"),
    ))
    .expect("DART");
    let _fred = tauri::async_runtime::block_on(store_optional_key(
        &news,
        &names,
        UiOptionalKey::Fred,
        FAKE_FRED,
    ))
    .expect("FRED");
    let dart =
        tauri::async_runtime::block_on(recheck_optional_key(&news, &names, UiOptionalKey::Dart))
            .expect("DART 확인");
    let after_dart = dart.checks.expect("확인 결과");
    assert_eq!(after_dart.dart, Some(check(UiKeyCheckResult::Confirmed)));
    assert_eq!(after_dart.fred, None);
    let fred =
        tauri::async_runtime::block_on(recheck_optional_key(&news, &names, UiOptionalKey::Fred))
            .expect("FRED 확인");
    let after_fred = fred.checks.expect("확인 결과");
    assert_eq!(after_fred.dart, Some(check(UiKeyCheckResult::Confirmed)));
    assert_eq!(after_fred.fred, Some(check(UiKeyCheckResult::KeyRejected)));
    let again =
        tauri::async_runtime::block_on(recheck_optional_key(&news, &names, UiOptionalKey::Dart))
            .expect("다시 확인");
    let latest = again.checks.expect("확인 결과");
    assert_eq!(latest.dart, Some(check(UiKeyCheckResult::QuotaExceeded)));
    assert_eq!(latest.fred, Some(check(UiKeyCheckResult::KeyRejected)));
    assert_eq!(
        probe.seen(),
        vec![
            (SecretKey::DartApiKey, FAKE_DART.as_bytes().to_vec()),
            (SecretKey::FredApiKey, FAKE_FRED.as_bytes().to_vec()),
            (SecretKey::DartApiKey, FAKE_DART.as_bytes().to_vec()),
        ],
        "공백을 뺀 그 키 값으로 확인한다"
    );
}

enum Gate {
    Ready(KeyCheckOutcome),
    Held(tokio::sync::oneshot::Receiver<()>, KeyCheckOutcome),
}

struct GatedProbe {
    gates: RwLock<Vec<Gate>>,
    called: std::sync::mpsc::SyncSender<SecretKey>,
}

impl KeyProbe for GatedProbe {
    fn check(&self, key: SecretKey, _value: SecretValue) -> BoxFuture<'_, KeyCheckOutcome> {
        self.called.send(key).expect("호출 알림");
        let gate = self
            .gates
            .write()
            .expect("잠금")
            .pop()
            .expect("준비한 결과");
        match gate {
            Gate::Ready(outcome) => Box::pin(std::future::ready(outcome)),
            Gate::Held(opened, outcome) => Box::pin(async move {
                opened.await.expect("풀림");
                outcome
            }),
        }
    }

    fn now(&self) -> Timestamp {
        checked_at()
    }
}

fn gated(outcomes: Vec<Gate>) -> (NewsSettingsIpcState, std::sync::mpsc::Receiver<SecretKey>) {
    let (called, calls) = std::sync::mpsc::sync_channel(8);
    let probe = Arc::new(GatedProbe {
        gates: RwLock::new(outcomes.into_iter().rev().collect()),
        called,
    });
    let news = NewsSettingsIpcState::new(
        Arc::new(MemoryNews::default()),
        Arc::new(ValueSecrets::default()),
        Arc::new(EventBus::default()),
    )
    .with_key_probe(probe);
    (news, calls)
}

fn held(outcome: KeyCheckOutcome) -> (Gate, Release) {
    let (release, opened) = tokio::sync::oneshot::channel::<()>();
    (Gate::Held(opened, outcome), Release(release))
}

struct Release(tokio::sync::oneshot::Sender<()>);

impl Release {
    fn open(self) {
        self.0.send(()).expect("풀기");
    }
}

#[test]
fn an_older_check_that_finishes_last_never_replaces_a_newer_result() {
    let (slow, release) = held(KeyCheckOutcome::Confirmed);
    let (news, calls) = gated(vec![slow, Gate::Ready(KeyCheckOutcome::KeyRejected)]);
    let names = InstrumentDirectory::default();
    let _saved = tauri::async_runtime::block_on(store_optional_key(
        &news,
        &names,
        UiOptionalKey::Dart,
        FAKE_DART,
    ))
    .expect("DART");
    let older = {
        let (state, directory) = (news.clone(), names.clone());
        tauri::async_runtime::spawn(async move {
            recheck_optional_key(&state, &directory, UiOptionalKey::Dart).await
        })
    };
    assert_eq!(calls.recv().expect("첫 확인 시작"), SecretKey::DartApiKey);
    let newer =
        tauri::async_runtime::block_on(recheck_optional_key(&news, &names, UiOptionalKey::Dart))
            .expect("새 확인");
    assert_eq!(
        newer.checks.expect("확인 결과").dart,
        Some(check(UiKeyCheckResult::KeyRejected))
    );
    release.open();
    let _older = tauri::async_runtime::block_on(older)
        .expect("작업")
        .expect("옛 확인");
    let shown = tauri::async_runtime::block_on(load_news(&news, &names)).expect("설정");
    assert_eq!(
        shown.checks.expect("확인 결과").dart,
        Some(check(UiKeyCheckResult::KeyRejected)),
        "늦게 끝난 옛 확인은 새 결과를 덮지 않는다"
    );
}

#[test]
fn saving_a_new_key_while_a_check_runs_drops_that_stale_result() {
    let (slow, release) = held(KeyCheckOutcome::KeyRejected);
    let (news, calls) = gated(vec![slow]);
    let names = InstrumentDirectory::default();
    let _saved = tauri::async_runtime::block_on(store_optional_key(
        &news,
        &names,
        UiOptionalKey::Fred,
        FAKE_FRED,
    ))
    .expect("FRED");
    let running = {
        let (state, directory) = (news.clone(), names.clone());
        tauri::async_runtime::spawn(async move {
            recheck_optional_key(&state, &directory, UiOptionalKey::Fred).await
        })
    };
    assert_eq!(calls.recv().expect("확인 시작"), SecretKey::FredApiKey);
    let replaced = tauri::async_runtime::block_on(store_optional_key(
        &news,
        &names,
        UiOptionalKey::Fred,
        "fake-fred-value-0003",
    ))
    .expect("새 FRED");
    assert_eq!(replaced.checks.expect("확인 칸").fred, None);
    release.open();
    let _stale = tauri::async_runtime::block_on(running)
        .expect("작업")
        .expect("옛 확인");
    let shown = tauri::async_runtime::block_on(load_news(&news, &names)).expect("설정");
    assert_eq!(
        shown.checks.expect("확인 결과").fred,
        None,
        "바뀐 키의 옛 결과를 보이지 않는다"
    );
}

#[test]
fn recheck_without_a_stored_key_calls_nothing_and_shows_no_result() {
    let probe = ScriptedProbe::new(&[]);
    let news = probed(Arc::clone(&probe));
    let names = InstrumentDirectory::default();
    let shown =
        tauri::async_runtime::block_on(recheck_optional_key(&news, &names, UiOptionalKey::Fred))
            .expect("다시 확인");
    let checks = shown.checks.expect("확인 결과");
    assert_eq!((checks.dart, checks.fred), (None, None));
    assert_eq!(probe.seen(), Vec::new());
}

#[test]
fn recheck_is_refused_when_no_probe_is_wired_and_plain_views_carry_no_checks() {
    let news = NewsSettingsIpcState::new(
        Arc::new(MemoryNews::default()),
        Arc::new(ValueSecrets::default()),
        Arc::new(EventBus::default()),
    );
    let names = InstrumentDirectory::default();
    let refused =
        tauri::async_runtime::block_on(recheck_optional_key(&news, &names, UiOptionalKey::Dart))
            .expect_err("확인 장치 없음");
    assert_eq!(refused.kind, IpcErrorKind::NoData);
    let plain = tauri::async_runtime::block_on(load_news(&news, &names)).expect("설정");
    assert_eq!(plain.checks, None);
    let text = serde_json::to_string(&plain).expect("직렬화");
    assert!(!text.contains("checks"), "{text}");
}

#[test]
fn every_outcome_has_its_own_wire_name() {
    let names: Vec<String> = [
        UiKeyCheckResult::Confirmed,
        UiKeyCheckResult::KeyRejected,
        UiKeyCheckResult::QuotaExceeded,
        UiKeyCheckResult::RateLimited,
        UiKeyCheckResult::IpBlocked,
        UiKeyCheckResult::AccountAction,
        UiKeyCheckResult::Unreachable,
        UiKeyCheckResult::ServiceTrouble,
    ]
    .iter()
    .map(|result| serde_json::to_string(result).expect("직렬화"))
    .collect();
    assert_eq!(
        names,
        [
            "\"confirmed\"",
            "\"key_rejected\"",
            "\"quota_exceeded\"",
            "\"rate_limited\"",
            "\"ip_blocked\"",
            "\"account_action\"",
            "\"unreachable\"",
            "\"service_trouble\"",
        ]
    );
}

#[test]
fn check_optional_key_response_matches_the_recorded_shape() {
    let probe = ScriptedProbe::new(&[KeyCheckOutcome::Confirmed, KeyCheckOutcome::Confirmed]);
    let news = probed(probe);
    let names = InstrumentDirectory::default();
    let _saved = tauri::async_runtime::block_on(store_optional_key(
        &news,
        &names,
        UiOptionalKey::Dart,
        FAKE_DART,
    ))
    .expect("DART");
    let shown =
        tauri::async_runtime::block_on(recheck_optional_key(&news, &names, UiOptionalKey::Dart))
            .expect("다시 확인");
    let path = Path::new("ipc/responses").join("check_optional_key.json");
    let mut actual = serde_json::to_string_pretty(&shown).expect("직렬화");
    actual.push('\n');
    assert!(!actual.contains(FAKE_DART));
    let recorded = fs::read_to_string(&path).expect("기록한 응답");
    assert_eq!(recorded, actual, "{} differs", path.display());
}
