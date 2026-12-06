use std::sync::{Arc, RwLock};

use application::{
    Clock, DisclosureCardFact, DisclosureTriggerLog, GetImportantDisclosureCards,
    ImportantDisclosureCard, RetryDelay, SystemFailure, SystemPort, SystemPortError,
};
use domain::{
    DisclosureGrade, DisclosureKey, InstrumentId, KindReceiptNo, Nanosecond, NormalizedUrl,
    OffsetSeconds, ReceiptNo, Symbol, Timestamp, UnixSeconds, UntrustedText,
};

use super::{
    DisclosureCardSource, ImportantDisclosureIpcState, UiDisclosureLevel, UiImportantDisclosure,
    load_important_disclosures,
};
use crate::ipc::error::IpcErrorKind;
use crate::ipc::instruments::HeldName;
use crate::ipc::state::BoxFuture;

const NOW: i64 = 1_796_817_600;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        at(NOW)
    }
}

struct Log(Vec<DisclosureCardFact>);

impl DisclosureTriggerLog for Log {
    fn recorded_since(
        &self,
        _since: Timestamp,
    ) -> impl Future<Output = Result<Vec<DisclosureCardFact>, SystemPortError>> + Send {
        std::future::ready(Ok(self.0.clone()))
    }
}

enum Stored {
    Facts(Vec<DisclosureCardFact>),
    Failed,
}

struct Source {
    stored: Stored,
    asked: RwLock<Vec<Vec<InstrumentId>>>,
}

impl DisclosureCardSource for Source {
    fn cards(
        &self,
        held: Vec<InstrumentId>,
    ) -> BoxFuture<'_, Result<Vec<ImportantDisclosureCard>, SystemPortError>> {
        Box::pin(async move {
            self.asked.write().expect("잠금").push(held.clone());
            match &self.stored {
                Stored::Facts(facts) => {
                    GetImportantDisclosureCards {
                        log: &Log(facts.clone()),
                        clock: &Fixed,
                    }
                    .execute(&held)
                    .await
                }
                Stored::Failed => Err(SystemPortError::new(
                    SystemPort::Repository,
                    SystemFailure::Unavailable(RetryDelay::Unknown),
                )),
            }
        })
    }
}

fn source(stored: Stored) -> Arc<Source> {
    Arc::new(Source {
        stored,
        asked: RwLock::new(Vec::new()),
    })
}

fn state(source: &Arc<Source>) -> ImportantDisclosureIpcState {
    let shared: Arc<dyn DisclosureCardSource> = Arc::<Source>::clone(source);
    ImportantDisclosureIpcState::new(shared)
}

fn id(raw: &str) -> InstrumentId {
    InstrumentId::try_new(raw).expect("종목")
}

fn held(raw: &str, symbol: &str, name: &str) -> HeldName {
    HeldName {
        instrument: id(raw),
        symbol: Symbol::try_new(symbol).expect("심볼"),
        name: name.to_owned(),
    }
}

fn fact(
    receipt: &str,
    instrument: &str,
    grade: DisclosureGrade,
    recorded: i64,
) -> DisclosureCardFact {
    DisclosureCardFact {
        key: DisclosureKey::from_receipt(ReceiptNo::Kind(
            KindReceiptNo::try_new(receipt).expect("접수"),
        )),
        instrument: id(instrument),
        title: UntrustedText::try_new(&format!("공시 {receipt}")).expect("제목"),
        url: NormalizedUrl::try_new(&format!("https://kind.krx.co.kr/d/{receipt}")).expect("주소"),
        grade,
        recorded_at: at(recorded),
    }
}

#[test]
fn held_disclosures_become_cards_with_names_and_levels() {
    let stored = source(Stored::Facts(vec![
        fact(
            "20261209000001",
            "KR005930",
            DisclosureGrade::High,
            NOW - 60,
        ),
        fact(
            "20261209000002",
            "KR000660",
            DisclosureGrade::Urgent,
            NOW - 600,
        ),
        fact(
            "20261209000003",
            "KR005930",
            DisclosureGrade::Normal,
            NOW - 30,
        ),
        fact(
            "20261209000004",
            "KR035420",
            DisclosureGrade::Urgent,
            NOW - 30,
        ),
    ]));
    let holdings = [
        held("KR005930", "005930", "삼성전자"),
        held("KR000660", "000660", "SK하이닉스"),
    ];
    let view =
        tauri::async_runtime::block_on(load_important_disclosures(&state(&stored), &holdings))
            .expect("카드");
    assert_eq!(
        view.cards,
        vec![
            UiImportantDisclosure {
                url: String::from("https://kind.krx.co.kr/d/20261209000002"),
                symbol: String::from("000660"),
                name: String::from("SK하이닉스"),
                title: String::from("공시 20261209000002"),
                level: UiDisclosureLevel::Urgent,
                recorded_at: String::from("2026-12-09T20:50:00+09:00"),
            },
            UiImportantDisclosure {
                url: String::from("https://kind.krx.co.kr/d/20261209000001"),
                symbol: String::from("005930"),
                name: String::from("삼성전자"),
                title: String::from("공시 20261209000001"),
                level: UiDisclosureLevel::High,
                recorded_at: String::from("2026-12-09T20:59:00+09:00"),
            },
        ]
    );
    assert_eq!(
        *stored.asked.read().expect("잠금"),
        vec![vec![id("KR005930"), id("KR000660")]]
    );
}

#[test]
fn no_holdings_reads_nothing_and_shows_no_cards() {
    let stored = source(Stored::Facts(vec![fact(
        "20261209000001",
        "KR005930",
        DisclosureGrade::Urgent,
        NOW - 60,
    )]));
    let view = tauri::async_runtime::block_on(load_important_disclosures(&state(&stored), &[]))
        .expect("빈 카드");
    assert_eq!(view.cards, Vec::new());
    assert_eq!(stored.asked.read().expect("잠금").len(), 0);
}

#[test]
fn storage_failures_are_errors_not_empty_cards() {
    let stored = source(Stored::Failed);
    let failure = tauri::async_runtime::block_on(load_important_disclosures(
        &state(&stored),
        &[held("KR005930", "005930", "삼성전자")],
    ));
    let Err(error) = failure else {
        panic!("읽기 실패");
    };
    assert_eq!(error.kind, IpcErrorKind::Retryable);
}
