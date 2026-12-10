use super::deterministic::candle_gap;
use super::{
    ResearchDetail, UiComparisonData, UiQuantComparisonRow, UiQuantRole, keep_scored_over_deferred,
};
use application::{
    AccessDenial, HttpStatus, MissingData, PortError, PortErrorKind, ReadEndpoint, RetryDelay,
    UnavailableCause,
};

fn candle_failure(kind: PortErrorKind) -> PortError {
    PortError::new(ReadEndpoint::Candles, HttpStatus::NotReceived, kind)
}

fn row(symbol: &str, role: UiQuantRole, data: UiComparisonData) -> UiQuantComparisonRow {
    UiQuantComparisonRow {
        symbol: symbol.to_owned(),
        display_name: symbol.to_owned(),
        role,
        detail: ResearchDetail::Available,
        data,
        scores: None,
    }
}

#[test]
fn rate_limited_or_unreachable_candles_wait_for_the_next_refresh_instead_of_failing() {
    for cause in [
        UnavailableCause::RateLimited,
        UnavailableCause::Network,
        UnavailableCause::ServerError,
        UnavailableCause::Maintenance,
    ] {
        assert_eq!(
            candle_gap(candle_failure(PortErrorKind::Unavailable {
                cause,
                retry: RetryDelay::Unknown,
            })),
            UiComparisonData::Deferred
        );
    }
}

#[test]
fn refused_or_missing_candles_stay_a_fetch_failure() {
    assert_eq!(
        candle_gap(candle_failure(PortErrorKind::AccessDenied(
            AccessDenial::InvalidCredentials
        ))),
        UiComparisonData::FetchFailed
    );
    assert_eq!(
        candle_gap(candle_failure(PortErrorKind::NotFound(MissingData::Stock))),
        UiComparisonData::FetchFailed
    );
}

#[test]
fn a_backfill_that_defers_again_keeps_rows_already_scored_in_the_same_report() {
    let shown = vec![
        row("000660", UiQuantRole::Candidate, UiComparisonData::Scored),
        row("089890", UiQuantRole::Candidate, UiComparisonData::Deferred),
    ];
    let retried = vec![
        row("000660", UiQuantRole::Candidate, UiComparisonData::Deferred),
        row("089890", UiQuantRole::Candidate, UiComparisonData::Deferred),
        row(
            "105560",
            UiQuantRole::Candidate,
            UiComparisonData::NoFinancials,
        ),
    ];
    let merged: Vec<(String, UiComparisonData)> = keep_scored_over_deferred(&shown, retried)
        .into_iter()
        .map(|kept| (kept.symbol, kept.data))
        .collect();
    assert_eq!(
        merged,
        vec![
            (String::from("000660"), UiComparisonData::Scored),
            (String::from("089890"), UiComparisonData::Deferred),
            (String::from("105560"), UiComparisonData::NoFinancials),
        ]
    );
}

#[test]
fn a_backfill_result_replaces_a_scored_row_when_the_retry_gives_a_definite_answer() {
    let shown = vec![row(
        "000660",
        UiQuantRole::Candidate,
        UiComparisonData::Scored,
    )];
    let retried = vec![row(
        "000660",
        UiQuantRole::Candidate,
        UiComparisonData::ShortHistory,
    )];
    let merged = keep_scored_over_deferred(&shown, retried);
    assert_eq!(
        merged.first().map(|kept| kept.data),
        Some(UiComparisonData::ShortHistory)
    );
}
