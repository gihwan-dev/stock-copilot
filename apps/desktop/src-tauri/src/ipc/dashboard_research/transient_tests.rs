use super::deterministic::candle_gap;
use super::{
    BackfillOutcome, BackfillRound, ResearchDetail, UiComparisonData, UiQuantComparisonRow,
    UiQuantRole, backfilled_rows,
};
use application::{
    AccessDenial, HttpStatus, MasterNotReady, MissingData, PortError, PortErrorKind, ReadEndpoint,
    RetryDelay, UnavailableCause,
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
fn an_expired_token_or_an_unready_master_defers_candles_instead_of_failing() {
    assert_eq!(
        candle_gap(candle_failure(PortErrorKind::Unavailable {
            cause: UnavailableCause::ExpiredToken,
            retry: RetryDelay::Unknown,
        })),
        UiComparisonData::Deferred
    );
    for not_ready in [
        MasterNotReady::StatusCoverage,
        MasterNotReady::IdentityContinuity,
        MasterNotReady::MissingInstrument,
    ] {
        assert_eq!(
            candle_gap(candle_failure(PortErrorKind::MasterNotReady(not_ready))),
            UiComparisonData::Deferred
        );
    }
}

fn shape(rows: Vec<UiQuantComparisonRow>) -> Vec<(String, UiComparisonData)> {
    rows.into_iter().map(|one| (one.symbol, one.data)).collect()
}

#[test]
fn a_retry_round_replaces_the_whole_table_with_one_rescored_set() {
    let shown = vec![
        row("000660", UiQuantRole::Candidate, UiComparisonData::Scored),
        row("089890", UiQuantRole::Candidate, UiComparisonData::Deferred),
    ];
    let retried = vec![
        row("000660", UiQuantRole::Candidate, UiComparisonData::Scored),
        row("089890", UiQuantRole::Candidate, UiComparisonData::Deferred),
        row(
            "105560",
            UiQuantRole::Candidate,
            UiComparisonData::NoFinancials,
        ),
    ];
    assert_eq!(
        backfilled_rows(&shown, BackfillOutcome::Rows(retried), BackfillRound::Retry).map(shape),
        Some(vec![
            (String::from("000660"), UiComparisonData::Scored),
            (String::from("089890"), UiComparisonData::Deferred),
            (String::from("105560"), UiComparisonData::NoFinancials),
        ])
    );
}

#[test]
fn a_retry_round_that_times_out_leaves_the_table_alone() {
    let shown = vec![row(
        "089890",
        UiQuantRole::Candidate,
        UiComparisonData::Deferred,
    )];
    assert_eq!(
        backfilled_rows(&shown, BackfillOutcome::TimedOut, BackfillRound::Retry).map(shape),
        None
    );
}

#[test]
fn the_final_round_turns_rows_still_waiting_into_a_fetch_failure() {
    let shown = vec![
        row("000660", UiQuantRole::Candidate, UiComparisonData::Scored),
        row("089890", UiQuantRole::Candidate, UiComparisonData::Deferred),
    ];
    let retried = vec![
        row("000660", UiQuantRole::Candidate, UiComparisonData::Scored),
        row("089890", UiQuantRole::Candidate, UiComparisonData::Deferred),
    ];
    let settled = vec![
        (String::from("000660"), UiComparisonData::Scored),
        (String::from("089890"), UiComparisonData::FetchFailed),
    ];
    assert_eq!(
        backfilled_rows(&shown, BackfillOutcome::Rows(retried), BackfillRound::Final).map(shape),
        Some(settled.clone())
    );
    assert_eq!(
        backfilled_rows(&shown, BackfillOutcome::TimedOut, BackfillRound::Final).map(shape),
        Some(settled)
    );
}

#[test]
fn a_retry_round_without_any_candidate_row_is_not_saved() {
    let shown = vec![row(
        "089890",
        UiQuantRole::Candidate,
        UiComparisonData::Deferred,
    )];
    let held_only = vec![row("005930", UiQuantRole::Held, UiComparisonData::Scored)];
    assert_eq!(
        backfilled_rows(
            &shown,
            BackfillOutcome::Rows(held_only),
            BackfillRound::Retry
        )
        .map(shape),
        None
    );
}

#[test]
fn a_final_round_without_any_candidate_row_still_settles_the_waiting_rows() {
    let shown = vec![
        row("005930", UiQuantRole::Held, UiComparisonData::Scored),
        row("089890", UiQuantRole::Candidate, UiComparisonData::Deferred),
    ];
    let settled = Some(vec![
        (String::from("005930"), UiComparisonData::Scored),
        (String::from("089890"), UiComparisonData::FetchFailed),
    ]);
    let held_only = vec![row("005930", UiQuantRole::Held, UiComparisonData::Scored)];
    assert_eq!(
        backfilled_rows(
            &shown,
            BackfillOutcome::Rows(held_only),
            BackfillRound::Final
        )
        .map(shape),
        settled
    );
    assert_eq!(
        backfilled_rows(
            &shown,
            BackfillOutcome::Rows(Vec::new()),
            BackfillRound::Final
        )
        .map(shape),
        settled
    );
}
