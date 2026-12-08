use std::future::{Future, ready};
use std::sync::Arc;

use application::{
    AiRunId, Clock, CollectedEntry, CollectedItemHandle, CollectedItemReads, CollectedKind,
    EstimateCommitOutcome, EstimateSubmissionRepository, ObservedCollectedItem, PortError,
    PublicationTime, ReasoningEffort, RecordOutcome, ScorecardObservationRepository,
    SignalCommitOutcome, SignalMutation, SignalRepository, SignalResponseRepository,
    SignalRevision, SignalSkip, SignalSkipHistory, SignalSkipRepository, SignalSnapshot,
    SignalSourceFacts, SystemPortError, TransactionRepository, Watchlist, WatchlistRepository,
    WatchlistStoreOutcome, WriteCompleted,
};
use domain::{
    AccountId, CalendarDate, CommonShare, Currency, DartReceiptNo, Disclosure,
    DisplayInstrumentName, EstimateAssignments, EstimateSubmissionRecord, HistoricalSignal,
    HistoricalSignalOccurrence, InstrumentId, IssuedEstimateTaskId, KnownMarket,
    KoreanMasterDetail, LiquidationTrading, ListingStatus, MarketCalendar, MasterCode,
    MasterInstrument, MasterInstrumentRow, MasterSecurityType, Nanosecond, NormalizedUrl,
    NxtTrading, OffsetSeconds, ReceiptNo, ResolvedOrderInstrument, RuleScorecardEntry,
    RuleSnapshotHead, ScorecardObservation, SettledRowSet, SignalResponse, Symbol, SyncRecord,
    Timestamp, TradingSuspension, UnixSeconds, UntrustedText,
};

use super::{MarketCalendars, SignalsIpcState};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::state::BoxFuture;

const NOW: i64 = 1_795_000_000;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0_u32),
        OffsetSeconds::new(0_i32),
    )
    .expect("시각")
}

fn sym(code: &str) -> Symbol {
    Symbol::try_new(code).expect("종목코드")
}

fn id(value: &str) -> InstrumentId {
    InstrumentId::try_new(value).expect("종목 ID")
}

fn kr_master(
    instrument_id: &str,
    symbol: &str,
    name: &str,
    common_share: CommonShare,
) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: sym(symbol),
        instrument_id: id(instrument_id),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: at(NOW),
    })
    .expect("마스터")
}

fn disclosure_row(
    handle: &str,
    receipt: &str,
    title: &str,
    instruments: &[&str],
) -> ObservedCollectedItem {
    ObservedCollectedItem {
        handle: CollectedItemHandle::try_new(handle).expect("핸들"),
        entry: CollectedEntry::Disclosure(Disclosure::new(
            ReceiptNo::Dart(DartReceiptNo::try_new(receipt).expect("접수번호")),
            NormalizedUrl::try_new(&format!(
                "https://dart.fss.or.kr/dsaf001/main.do?rcpNo={receipt}"
            ))
            .expect("주소"),
            UntrustedText::try_new(title).expect("제목"),
            None,
        )),
        published_at: PublicationTime::Known(at(NOW - 3_600)),
        collected_at: at(NOW - 3_000),
        instruments: instruments.iter().map(|code| id(code)).collect(),
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        at(NOW)
    }
}

struct NoCalendars;

impl MarketCalendars for NoCalendars {
    fn calendar_on(
        &self,
        _market: KnownMarket,
        _date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        Box::pin(ready(Err(PortError::new(
            application::ReadEndpoint::Quotes,
            application::HttpStatus::NotReceived,
            application::PortErrorKind::InvalidResponse(application::ResponseMismatch::Validation),
        ))))
    }
}

struct MemorySignalsRepository {
    disclosures: Vec<ObservedCollectedItem>,
}

impl SignalRepository for MemorySignalsRepository {
    fn snapshot(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<SignalSnapshot, SystemPortError>> + Send {
        ready(Ok(SignalSnapshot {
            revision: SignalRevision::new(0_u64),
            submission: None,
            current: None,
        }))
    }

    fn commit(
        &self,
        _instrument: &InstrumentId,
        _expected: &SignalSnapshot,
        _mutation: &SignalMutation,
    ) -> impl Future<Output = Result<SignalCommitOutcome, SystemPortError>> + Send {
        ready(Ok(SignalCommitOutcome::Conflict))
    }

    fn occurrences(
        &self,
        _instrument: &InstrumentId,
        _identity: &ResolvedOrderInstrument,
    ) -> impl Future<Output = Result<Vec<HistoricalSignalOccurrence>, SystemPortError>> + Send {
        ready(Ok(Vec::new()))
    }

    fn sources(
        &self,
        _task: &IssuedEstimateTaskId,
    ) -> impl Future<Output = Result<SignalSourceFacts, SystemPortError>> + Send {
        ready(Ok(SignalSourceFacts::default()))
    }

    fn current(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Vec<HistoricalSignal>, SystemPortError>> + Send {
        ready(Ok(Vec::new()))
    }
}

impl EstimateSubmissionRepository for MemorySignalsRepository {
    fn submission_records(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<
        Output = Result<Vec<EstimateSubmissionRecord<AiRunId, ReasoningEffort>>, SystemPortError>,
    > + Send {
        ready(Ok(Vec::new()))
    }

    fn assignments(
        &self,
    ) -> impl Future<Output = Result<EstimateAssignments<AiRunId>, SystemPortError>> + Send {
        ready(Ok(EstimateAssignments::default()))
    }

    fn commit_submission(
        &self,
        _previous: &EstimateAssignments<AiRunId>,
        _next: &EstimateAssignments<AiRunId>,
        _records: &[EstimateSubmissionRecord<AiRunId, ReasoningEffort>],
    ) -> impl Future<Output = Result<EstimateCommitOutcome, SystemPortError>> + Send {
        ready(Ok(EstimateCommitOutcome::Conflict))
    }
}

impl SignalSkipRepository for MemorySignalsRepository {
    fn record_skip(
        &self,
        _skip: &SignalSkip,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }
}

impl SignalSkipHistory for MemorySignalsRepository {
    fn latest_skip(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Option<Timestamp>, SystemPortError>> + Send {
        ready(Ok(None))
    }
}

impl ScorecardObservationRepository for MemorySignalsRepository {
    fn scorecard_observations(
        &self,
    ) -> impl Future<Output = Result<Vec<ScorecardObservation>, SystemPortError>> + Send {
        ready(Ok(Vec::new()))
    }
}

impl SignalResponseRepository for MemorySignalsRepository {
    fn snapshot_heads(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Vec<RuleSnapshotHead>, SystemPortError>> + Send {
        ready(Ok(Vec::new()))
    }

    fn record_response(
        &self,
        _response: &SignalResponse,
    ) -> impl Future<Output = Result<RecordOutcome, SystemPortError>> + Send {
        ready(Ok(RecordOutcome::Recorded))
    }

    fn scorecard_entries(
        &self,
    ) -> impl Future<Output = Result<Vec<RuleScorecardEntry>, SystemPortError>> + Send {
        ready(Ok(Vec::new()))
    }
}

impl CollectedItemReads for MemorySignalsRepository {
    fn collected_since(
        &self,
        kind: CollectedKind,
        since: Timestamp,
    ) -> impl Future<Output = Result<Vec<ObservedCollectedItem>, SystemPortError>> + Send {
        let matched = match kind {
            CollectedKind::Disclosure => self
                .disclosures
                .iter()
                .filter(|row| row.collected_at >= since)
                .cloned()
                .collect(),
            CollectedKind::News => Vec::new(),
        };
        ready(Ok(matched))
    }

    fn collected_item(
        &self,
        handle: &CollectedItemHandle,
    ) -> impl Future<Output = Result<Option<ObservedCollectedItem>, SystemPortError>> + Send {
        let found = self
            .disclosures
            .iter()
            .find(|row| &row.handle == handle)
            .cloned();
        ready(Ok(found))
    }
}

impl TransactionRepository for MemorySignalsRepository {
    fn record(
        &self,
        _account: &AccountId,
        _record: &SyncRecord<SettledRowSet>,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }

    fn latest(
        &self,
        _account: &AccountId,
    ) -> impl Future<Output = Result<Option<SyncRecord<SettledRowSet>>, SystemPortError>> + Send
    {
        ready(Ok(None))
    }
}

impl WatchlistRepository for MemorySignalsRepository {
    fn load(&self) -> impl Future<Output = Result<Watchlist, SystemPortError>> + Send {
        ready(Ok(Watchlist::default()))
    }

    fn store(
        &self,
        _previous: &Watchlist,
        _next: &Watchlist,
    ) -> impl Future<Output = Result<WatchlistStoreOutcome, SystemPortError>> + Send {
        ready(Ok(WatchlistStoreOutcome::Conflict))
    }
}

#[test]
fn signals_ipc_state_with_directory_reads_parent_risk_disclosures_for_preferred_share() {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("KR7005380001", "005380", "현대차", CommonShare::Common),
        kr_master("KR7005382007", "005387", "현대차2우B", CommonShare::Other),
    ]);
    let repository = Arc::new(MemorySignalsRepository {
        disclosures: vec![
            disclosure_row(
                "d-parent",
                "20261112000041",
                "현대자동차 유상증자 결정",
                &["005380"],
            ),
            disclosure_row(
                "d-pref",
                "20261112000042",
                "현대차2우B 배당기준일 안내",
                &["005387"],
            ),
        ],
    });
    let state = SignalsIpcState::new_with_directory(
        repository,
        Arc::new(NoCalendars),
        Arc::new(FixedClock),
        directory,
    );

    let pref_risk = tauri::async_runtime::block_on(state.board.risk_disclosures(sym("005387")))
        .expect("우선주 위험 공시");
    let pref_titles: Vec<&str> = pref_risk
        .iter()
        .map(|fact| fact.title.as_untrusted_str())
        .collect();
    assert_eq!(
        pref_titles,
        vec!["현대자동차 유상증자 결정", "현대차2우B 배당기준일 안내"],
        "디렉터리가 연결된 SignalsIpcState는 우선주 조회 시 본주 위험 공시를 포함해야 한다",
    );

    let common_risk = tauri::async_runtime::block_on(state.board.risk_disclosures(sym("005380")))
        .expect("본주 위험 공시");
    let common_titles: Vec<&str> = common_risk
        .iter()
        .map(|fact| fact.title.as_untrusted_str())
        .collect();
    assert_eq!(
        common_titles,
        vec!["현대자동차 유상증자 결정"],
        "본주 위험 공시 조회에는 우선주 전용 공시가 섞이지 않아야 한다",
    );
}
