use std::time::Duration;

use super::{UiComparisonData, deterministic};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Row(u8);

async fn after(wait: Duration, row: Row) -> Result<Row, UiComparisonData> {
    tokio::time::sleep(wait).await;
    Ok(row)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("런타임")
}

#[test]
fn rows_after_the_comparison_budget_are_deferred_and_earlier_rows_stay() {
    let results = runtime().block_on(deterministic::gather_within(
        vec![
            Box::pin(after(Duration::ZERO, Row(1))),
            Box::pin(after(Duration::from_millis(10), Row(2))),
            Box::pin(after(Duration::from_secs(30), Row(3))),
            Box::pin(after(Duration::from_millis(10), Row(4))),
        ],
        Duration::from_millis(200),
    ));
    assert_eq!(
        results,
        vec![
            Ok(Row(1)),
            Ok(Row(2)),
            Err(UiComparisonData::Deferred),
            Err(UiComparisonData::Deferred),
        ]
    );
}

#[test]
fn failures_inside_the_budget_keep_their_own_reason() {
    let results = runtime().block_on(deterministic::gather_within(
        vec![
            std::future::ready(Err::<Row, _>(UiComparisonData::KeyMissing)),
            std::future::ready(Ok(Row(5))),
        ],
        Duration::from_secs(5),
    ));
    assert_eq!(results, vec![Err(UiComparisonData::KeyMissing), Ok(Row(5))]);
}
