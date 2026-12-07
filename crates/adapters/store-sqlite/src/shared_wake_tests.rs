use crate::tests::{Fixture, clock, key, runtime};
use crate::{Database, DatabasePath, SharedDatabase, SharedWakeTriggers, SqliteRepositories};
use application::{
    DisclosureRepository, DisclosureTriggerLog, SystemFailure, SystemPort, SystemPortError,
    TriggerWrite, WakeTriggerRepository,
};
use domain::{
    Disclosure, DisclosureAction, DisclosureGrade, DisclosureKey, InstrumentId, KindReceiptNo,
    Nanosecond, NormalizedUrl, OffsetSeconds, ReceiptNo, Timestamp, UnixSeconds, UntrustedText,
    WakeTrigger,
};

fn receipt(raw: &str) -> ReceiptNo {
    ReceiptNo::Kind(KindReceiptNo::try_new(raw).expect("접수"))
}

fn disclosure(raw: &str, url: &str) -> Disclosure {
    Disclosure::new(
        receipt(raw),
        NormalizedUrl::try_new(url).expect("주소"),
        UntrustedText::try_new("매매거래정지").expect("제목"),
        None,
    )
}

fn trigger(raw: &str, grade: DisclosureGrade, action: DisclosureAction) -> WakeTrigger {
    WakeTrigger::Disclosure {
        key: DisclosureKey::from_receipt(receipt(raw)),
        instrument: InstrumentId::try_new("005930").expect("종목"),
        grade,
        action,
    }
}

fn long_ago() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(0),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

#[test]
fn shared_wake_triggers_are_unavailable_before_the_database_opens() {
    let repositories = SqliteRepositories::new(SharedDatabase::new());
    let time = clock();
    let triggers = SharedWakeTriggers::new(&repositories, &time);
    let unavailable = SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(application::RetryDelay::Unknown),
    );
    runtime().block_on(async {
        assert_eq!(
            triggers
                .record(&WakeTrigger::PriceMove(
                    InstrumentId::try_new("005930").expect("종목")
                ))
                .await,
            Err(unavailable)
        );
        assert_eq!(triggers.recorded_since(long_ago()).await, Err(unavailable));
    });
}

#[test]
fn recorded_disclosure_actions_are_remembered_for_notifications() {
    let fixture = Fixture::new();
    let shared = SharedDatabase::new();
    let repositories = SqliteRepositories::new(shared.clone());
    let time = clock();
    runtime().block_on(async {
        let database =
            Database::open(&DatabasePath::new(fixture.path()), &key(), &time).expect("열기");
        assert!(shared.install(database).await.is_none());
        let triggers = SharedWakeTriggers::new(&repositories, &time);
        let urgent = trigger(
            "20261207000001",
            DisclosureGrade::Urgent,
            DisclosureAction::WakeAndNotify,
        );
        let high = trigger(
            "20261207000002",
            DisclosureGrade::High,
            DisclosureAction::Wake,
        );
        let urgent_key = DisclosureKey::from_receipt(receipt("20261207000001"));
        let high_key = DisclosureKey::from_receipt(receipt("20261207000002"));
        assert_eq!(repositories.recorded_disclosure_action(&urgent_key), None);
        assert_eq!(triggers.record(&urgent).await, Ok(TriggerWrite::Recorded));
        assert_eq!(triggers.record(&high).await, Ok(TriggerWrite::Recorded));
        assert_eq!(
            triggers.record(&urgent).await,
            Ok(TriggerWrite::AlreadyRecorded)
        );
        assert_eq!(
            repositories.recorded_disclosure_action(&urgent_key),
            Some(DisclosureAction::WakeAndNotify)
        );
        assert_eq!(
            repositories.recorded_disclosure_action(&high_key),
            Some(DisclosureAction::Wake)
        );
        let lower = WakeTrigger::Disclosure {
            key: urgent_key.clone(),
            instrument: InstrumentId::try_new("000660").expect("종목"),
            grade: DisclosureGrade::High,
            action: DisclosureAction::Wake,
        };
        assert_eq!(triggers.record(&lower).await, Ok(TriggerWrite::Recorded));
        assert_eq!(
            repositories.recorded_disclosure_action(&urgent_key),
            Some(DisclosureAction::WakeAndNotify)
        );
        assert_eq!(
            repositories.clone().recorded_disclosure_action(&high_key),
            Some(DisclosureAction::Wake)
        );
    });
}

#[test]
fn shared_wake_triggers_feed_the_disclosure_log() {
    let fixture = Fixture::new();
    let shared = SharedDatabase::new();
    let repositories = SqliteRepositories::new(shared.clone());
    let time = clock();
    runtime().block_on(async {
        let database =
            Database::open(&DatabasePath::new(fixture.path()), &key(), &time).expect("열기");
        assert!(shared.install(database).await.is_none());
        repositories
            .store_disclosure(&disclosure("20261207000003", "https://kind.krx.co.kr/d/3"))
            .await
            .expect("공시 저장");
        let triggers = SharedWakeTriggers::new(&repositories, &time);
        let _written = triggers
            .record(&trigger(
                "20261207000003",
                DisclosureGrade::Urgent,
                DisclosureAction::WakeAndNotify,
            ))
            .await
            .expect("기록");
        let facts = triggers.recorded_since(long_ago()).await.expect("조회");
        assert_eq!(facts.len(), 1);
        assert_eq!(
            facts.first().map(|fact| fact.grade),
            Some(DisclosureGrade::Urgent)
        );
        assert_eq!(
            facts.first().map(|fact| fact.url.as_str().to_owned()),
            Some(String::from("https://kind.krx.co.kr/d/3"))
        );
    });
}
