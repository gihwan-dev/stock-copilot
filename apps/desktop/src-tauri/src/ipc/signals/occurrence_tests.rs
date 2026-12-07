use std::sync::{Arc, RwLock};

use application::{
    Clock, PortError, ScorecardView, SignalRevision, SignalSkip, SignalSnapshot, SignalSourceFacts,
    SkipOccurrenceError, SkipReason, SystemFailure, SystemPort, SystemPortError,
};
use domain::{
    CalendarDate, CommonShare, Currency, DisplayInstrumentName, InstrumentId, IssuedEstimateTaskId,
    KnownMarket, KoreanMasterDetail, LiquidationTrading, ListingStatus, MarketCalendar, MasterCode,
    MasterInstrument, MasterInstrumentRow, MasterSecurityType, Nanosecond, NxtTrading,
    OffsetSeconds, RuleSignalSnapshotId, Symbol, Timestamp, TradingSuspension, UnixSeconds,
};
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::{
    MarketCalendars, SignalBoard, SignalsIpcState, SkipSignalOccurrenceRequest, SubmissionRecord,
    UiSkipOutcome, skip_signal_occurrence,
};
use crate::holdings_link::InstrumentDirectory;
use crate::ipc::error::IpcErrorKind;
use crate::ipc::state::BoxFuture;

fn at() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_795_564_800),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn samsung() -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: Symbol::try_new("005930").expect("심볼"),
        instrument_id: InstrumentId::try_new("inst-1").expect("ID"),
        name: DisplayInstrumentName::try_new("삼성전자").expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: at(),
    })
    .expect("마스터")
}

type Skipped = (InstrumentId, RuleSignalSnapshotId, Option<String>);

#[derive(Default)]
struct Board {
    known: Option<RuleSignalSnapshotId>,
    failing: Option<SystemPortError>,
    skipped: RwLock<Vec<Skipped>>,
}

fn unused<T: Send + 'static>() -> BoxFuture<'static, Result<T, SystemPortError>> {
    Box::pin(std::future::ready(Err(SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(application::RetryDelay::Unknown),
    ))))
}

impl SignalBoard for Board {
    fn snapshot(
        &self,
        _instrument: InstrumentId,
    ) -> BoxFuture<'_, Result<SignalSnapshot, SystemPortError>> {
        Box::pin(std::future::ready(Ok(SignalSnapshot {
            revision: SignalRevision::new(0),
            submission: None,
            current: None,
        })))
    }

    fn records(
        &self,
        _instrument: InstrumentId,
    ) -> BoxFuture<'_, Result<Vec<SubmissionRecord>, SystemPortError>> {
        unused()
    }

    fn source_facts(
        &self,
        _task: IssuedEstimateTaskId,
    ) -> BoxFuture<'_, Result<SignalSourceFacts, SystemPortError>> {
        unused()
    }

    fn latest_skip(
        &self,
        _instrument: InstrumentId,
    ) -> BoxFuture<'_, Result<Option<Timestamp>, SystemPortError>> {
        unused()
    }

    fn skip(
        &self,
        _instrument: InstrumentId,
        _reason: Option<SkipReason>,
    ) -> BoxFuture<'_, Result<SignalSkip, SystemPortError>> {
        unused()
    }

    fn scorecards(&self) -> BoxFuture<'_, Option<ScorecardView>> {
        Box::pin(std::future::ready(None))
    }

    fn skip_occurrence(
        &self,
        instrument: InstrumentId,
        snapshot: RuleSignalSnapshotId,
        reason: Option<SkipReason>,
    ) -> BoxFuture<'_, Result<SignalSkip, SkipOccurrenceError>> {
        if let Some(failure) = self.failing {
            return Box::pin(std::future::ready(Err(SkipOccurrenceError::Storage(
                failure,
            ))));
        }
        if self.known.as_ref() != Some(&snapshot) {
            return Box::pin(std::future::ready(Err(
                SkipOccurrenceError::UnknownSnapshot,
            )));
        }
        self.skipped.write().expect("잠금").push((
            instrument.clone(),
            snapshot,
            reason.as_ref().map(|text| text.as_str().to_owned()),
        ));
        Box::pin(std::future::ready(Ok(SignalSkip {
            instrument,
            reason,
            skipped_at: at(),
        })))
    }
}

struct NoCalendars;

impl MarketCalendars for NoCalendars {
    fn calendar_on(
        &self,
        _market: KnownMarket,
        _date: CalendarDate,
    ) -> BoxFuture<'_, Result<MarketCalendar, PortError>> {
        Box::pin(std::future::ready(Err(PortError::new(
            application::ReadEndpoint::Quotes,
            application::HttpStatus::NotReceived,
            application::PortErrorKind::InvalidResponse(application::ResponseMismatch::Validation),
        ))))
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        at()
    }
}

fn app_with(board: Arc<Board>) -> tauri::App<tauri::test::MockRuntime> {
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let _signals = tauri::Manager::manage(
        &app,
        SignalsIpcState {
            proposals: None,
            board,
            calendars: Arc::new(NoCalendars),
            clock: Arc::new(FixedClock),
            cached: Arc::default(),
        },
    );
    let directory = InstrumentDirectory::default();
    directory.replace(&[samsung()]);
    let _names = tauri::Manager::manage(&app, directory);
    app
}

fn snap(id: &str) -> RuleSignalSnapshotId {
    RuleSignalSnapshotId::try_new(id).expect("스냅숏")
}

fn request(symbol: &str, snapshot: &str, reason: &str) -> SkipSignalOccurrenceRequest {
    SkipSignalOccurrenceRequest {
        symbol: String::from(symbol),
        snapshot: String::from(snapshot),
        reason: String::from(reason),
    }
}

fn call(
    app: &tauri::App<tauri::test::MockRuntime>,
    body: SkipSignalOccurrenceRequest,
) -> Result<super::UiSkipResult, crate::ipc::error::IpcError> {
    tauri::async_runtime::block_on(skip_signal_occurrence(app.handle().clone(), body))
}

#[test]
fn skipping_a_shown_occurrence_passes_its_snapshot_and_trimmed_reason() {
    let board = Arc::new(Board {
        known: Some(snap("snap-1")),
        ..Board::default()
    });
    let app = app_with(Arc::clone(&board));
    let recorded =
        call(&app, request("005930", "snap-1", "  거래량이 너무 적어요 ")).expect("건너뜀");
    assert_eq!(recorded.outcome, UiSkipOutcome::Recorded);
    assert_eq!(
        *board.skipped.read().expect("잠금"),
        vec![(
            InstrumentId::try_new("inst-1").expect("ID"),
            snap("snap-1"),
            Some(String::from("거래량이 너무 적어요")),
        )]
    );
}

#[test]
fn unknown_snapshots_symbols_and_bad_input_are_refused_without_recording() {
    let board = Arc::new(Board {
        known: Some(snap("snap-1")),
        ..Board::default()
    });
    let app = app_with(Arc::clone(&board));
    let cases = [
        (request("005930", "snap-9", ""), IpcErrorKind::NoData),
        (request("123456", "snap-1", ""), IpcErrorKind::NoData),
        (request("005930", "", ""), IpcErrorKind::UserFixable),
        (request("", "snap-1", ""), IpcErrorKind::UserFixable),
        (
            request("005930", "snap-1", "첫 줄\n둘째 줄"),
            IpcErrorKind::UserFixable,
        ),
    ];
    for (body, expected) in cases {
        assert_eq!(call(&app, body).expect_err("거부").kind, expected);
    }
    assert!(board.skipped.read().expect("잠금").is_empty());
}

#[test]
fn a_storage_failure_is_retryable_and_unknown_fields_are_refused() {
    let board = Arc::new(Board {
        known: Some(snap("snap-1")),
        failing: Some(SystemPortError::new(
            SystemPort::Repository,
            SystemFailure::Unavailable(application::RetryDelay::Unknown),
        )),
        ..Board::default()
    });
    let app = app_with(board);
    assert_eq!(
        call(&app, request("005930", "snap-1", ""))
            .expect_err("저장 실패")
            .kind,
        IpcErrorKind::Retryable
    );
    let _refused = serde_json::from_str::<SkipSignalOccurrenceRequest>(
        r#"{"symbol":"005930","snapshot":"snap-1","reason":"","card":"1"}"#,
    )
    .expect_err("모르는 필드");
}
