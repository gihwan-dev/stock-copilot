use std::time::Duration;

use tokio::time::Instant;

use super::{UiComparisonData, deterministic};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Row(u8);

async fn after(wait: Duration, row: Row) -> Result<Row, UiComparisonData> {
    tokio::time::sleep(wait).await;
    Ok(row)
}

#[test]
fn rows_after_the_comparison_deadline_are_deferred_and_earlier_rows_stay() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("런타임");
    let started = std::time::Instant::now();
    let results = runtime.block_on(async {
        let deadline = Instant::now() + Duration::from_millis(200);
        deterministic::gather_until(
            vec![
                Box::pin(after(Duration::ZERO, Row(1))),
                Box::pin(after(Duration::from_millis(10), Row(2))),
                Box::pin(after(Duration::from_secs(30), Row(3))),
                Box::pin(after(Duration::from_millis(10), Row(4))),
            ],
            deadline,
        )
        .await
    });
    assert!(started.elapsed() < Duration::from_secs(5));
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
fn failures_inside_the_deadline_keep_their_own_reason() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("런타임");
    let results = runtime.block_on(deterministic::gather_until(
        vec![std::future::ready(Err::<Row, _>(
            UiComparisonData::KeyMissing,
        ))],
        Instant::now() + Duration::from_secs(5),
    ));
    assert_eq!(results, vec![Err(UiComparisonData::KeyMissing)]);
}
