use crate::tests::{Fixture, clock, key, runtime, timestamp};
use crate::{Database, DatabasePath, SharedDatabase, SqliteRepositories, sql};
use domain::{Nanosecond, OffsetSeconds, TimeInterval, Timestamp, UnixSeconds};

fn ts(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

#[test]
fn prepared_submission_queries_prepare_and_handle_empty_and_closed_store() {
    let closed = SqliteRepositories::new(SharedDatabase::new());
    let window = TimeInterval::try_new(ts(100), ts(200)).expect("구간");
    let _err = runtime()
        .block_on(crate::load_prepared_submissions(&closed, window))
        .expect_err("닫힌 저장소는 오류를 돌려준다");

    let fixture = Fixture::new();
    let shared = SharedDatabase::new();
    let repositories = SqliteRepositories::new(shared.clone());
    runtime().block_on(async {
        let database =
            Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
        database
            .read(|connection| {
                let _prepared_audit = connection.prepare(sql::audit::PREPARED_SUBMISSIONS)?;
                let _prepared_draft =
                    connection.prepare(sql::signals::LATEST_DRAFT_EVIDENCE_BY_ID)?;
                Ok(())
            })
            .await
            .expect("SQL 준비");
        assert!(shared.install(database).await.is_none());

        let loaded = crate::load_prepared_submissions(&repositories, window)
            .await
            .expect("조회");
        assert_eq!(loaded, []);

        let now = timestamp();
        let proposal =
            domain::ProposalId::new(domain::ClientOrderId::try_new("sc-ord-no-draft").expect("키"));
        let client = proposal.as_client_order_id().clone();
        let _committed = crate::commit_prepared_submission(&repositories, &proposal, &client, now)
            .await
            .expect("커밋");
        let around_now = TimeInterval::try_new(
            ts(now.utc_seconds().as_i64().saturating_sub(60)),
            ts(now.utc_seconds().as_i64().saturating_add(60)),
        )
        .expect("구간");
        let skipped = crate::load_prepared_submissions(&repositories, around_now)
            .await
            .expect("초안 없는 준비 기록은 건너뛴다");
        assert_eq!(skipped, []);
    });
}
