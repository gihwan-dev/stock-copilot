use std::path::PathBuf;
use std::sync::Arc;

use application::{
    ExportFilePath, RetryDelay, RuleSignalExportReceipt, SystemFailure, SystemPort, SystemPortError,
};
use domain::{
    CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond, OffsetSeconds,
    RuleSignalExportCount, Timestamp, UnixSeconds,
};
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::{
    GetRuleSignalScorecardRequest, RuleScorecardScope, RuleSignalExportIpcState,
    RuleSignalExportSource, UiRuleScorecardStatus, get_rule_signal_scorecard,
};
use crate::ipc::error::IpcErrorKind;
use crate::ipc::state::BoxFuture;

fn ts_kst() -> Timestamp {
    let midnight = CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(6),
    )
    .expect("날짜")
    .start_at_offset(OffsetSeconds::new(32_400))
    .expect("자정");
    Timestamp::from_parts(
        UnixSeconds::new(midnight.utc_seconds().as_i64().saturating_add(75_600)),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

struct StubExporter(Result<RuleSignalExportReceipt, SystemPortError>);

impl RuleSignalExportSource for StubExporter {
    fn export(
        &self,
        _export_dir: PathBuf,
    ) -> BoxFuture<'_, Result<RuleSignalExportReceipt, SystemPortError>> {
        Box::pin(std::future::ready(self.0.clone()))
    }
}

fn export_request() -> GetRuleSignalScorecardRequest {
    GetRuleSignalScorecardRequest {
        scope: RuleScorecardScope::ExportRuleSignals,
    }
}

#[test]
fn export_scope_requires_state_and_returns_export_summary() {
    let parsed: GetRuleSignalScorecardRequest =
        serde_json::from_str(r#"{"scope":"export-rule-signals"}"#).expect("요청 파싱");
    assert_eq!(parsed.scope, RuleScorecardScope::ExportRuleSignals);
    let _rejected = serde_json::from_str::<GetRuleSignalScorecardRequest>(
        r#"{"scope":"export-rule-signals","extra":1}"#,
    )
    .expect_err("알 수 없는 필드 거부");

    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let missing = tauri::async_runtime::block_on(get_rule_signal_scorecard(
        app.handle().clone(),
        export_request(),
    ))
    .expect_err("상태 없음");
    assert_eq!(missing.kind, IpcErrorKind::NoData);

    let receipt = RuleSignalExportReceipt::new(
        RuleSignalExportCount::new(14),
        ts_kst(),
        ExportFilePath::new(PathBuf::from(
            "/tmp/exports/rule-signals/rule-signals-latest.json",
        )),
        ExportFilePath::new(PathBuf::from(
            "/tmp/exports/rule-signals/rule-signals-2026-12-06.json",
        )),
    );
    let _managed = tauri::Manager::manage(
        &app,
        RuleSignalExportIpcState::from_source(Arc::new(StubExporter(Ok(receipt)))),
    );
    let view = tauri::async_runtime::block_on(get_rule_signal_scorecard(
        app.handle().clone(),
        export_request(),
    ))
    .expect("내보내기 성공");
    assert_eq!(view.status, UiRuleScorecardStatus::Empty);
    let summary = view.export_summary.expect("내보내기 요약");
    assert_eq!(summary.exported_count, "14");
    assert_eq!(
        summary.saved_path,
        "/tmp/exports/rule-signals/rule-signals-latest.json"
    );
    assert_eq!(summary.exported_at, "2026-12-06T21:00:00+09:00");
}

#[test]
fn export_scope_maps_storage_failure_to_retryable_error() {
    let app = mock_builder()
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let failure = SystemPortError::new(
        SystemPort::Repository,
        SystemFailure::Unavailable(RetryDelay::Unknown),
    );
    let _managed = tauri::Manager::manage(
        &app,
        RuleSignalExportIpcState::from_source(Arc::new(StubExporter(Err(failure)))),
    );
    let err = tauri::async_runtime::block_on(get_rule_signal_scorecard(
        app.handle().clone(),
        export_request(),
    ))
    .expect_err("실패 전파");
    assert_eq!(err.kind, IpcErrorKind::Retryable);
}
