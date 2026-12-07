use crate::tests::{Fixture, clock, key, runtime, timestamp};
use crate::{Database, DatabasePath, SharedDatabase, SqliteRepositories};
use application::ProposalStanding;
use domain::{ClientOrderId, ProposalId};

fn proposal(text: &str) -> (ProposalId, ClientOrderId) {
    let id = ClientOrderId::try_new(text).expect("주문 번호");
    (ProposalId::new(id.clone()), id)
}

async fn opened_with_drafts(
    fixture: &Fixture,
    shared: &SharedDatabase,
    drafts: &[(&'static str, &'static str)],
) {
    let database =
        Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    for &(proposal_id, instrument) in drafts {
        let row = database
            .write(move |transaction| {
                transaction.execute(
                    crate::sql::signals_tests::INSERT_DRAFT_ROW,
                    rusqlite::params![proposal_id, instrument],
                )
            })
            .await;
        assert_eq!(row, Ok(1));
    }
    assert!(shared.install(database).await.is_none());
}

#[test]
fn the_latest_unconsumed_draft_of_its_instrument_is_current() {
    let fixture = Fixture::new();
    let shared = SharedDatabase::new();
    let repositories = SqliteRepositories::new(shared.clone());
    let (current, _client) = proposal("sc-ord-0001");
    runtime().block_on(async {
        opened_with_drafts(&fixture, &shared, &[("sc-ord-0001", "sample-a")]).await;
        assert_eq!(
            crate::proposal_standing(&repositories, &current).await,
            Ok(ProposalStanding::Current)
        );
    });
}

#[test]
fn an_unknown_proposal_is_not_current() {
    let fixture = Fixture::new();
    let shared = SharedDatabase::new();
    let repositories = SqliteRepositories::new(shared.clone());
    let (unknown, _client) = proposal("sc-ord-9999");
    runtime().block_on(async {
        opened_with_drafts(&fixture, &shared, &[("sc-ord-0001", "sample-a")]).await;
        assert_eq!(
            crate::proposal_standing(&repositories, &unknown).await,
            Ok(ProposalStanding::NotCurrent)
        );
    });
}

#[test]
fn a_consumed_proposal_is_not_current() {
    let fixture = Fixture::new();
    let shared = SharedDatabase::new();
    let repositories = SqliteRepositories::new(shared.clone());
    let (consumed, client) = proposal("sc-ord-0001");
    runtime().block_on(async {
        opened_with_drafts(&fixture, &shared, &[("sc-ord-0001", "sample-a")]).await;
        let _recorded =
            crate::commit_prepared_submission(&repositories, &consumed, &client, timestamp()).await;
        assert_eq!(
            crate::proposal_standing(&repositories, &consumed).await,
            Ok(ProposalStanding::NotCurrent)
        );
    });
}

#[test]
fn an_older_draft_of_the_same_instrument_is_not_current() {
    let fixture = Fixture::new();
    let shared = SharedDatabase::new();
    let repositories = SqliteRepositories::new(shared.clone());
    let (older, _older_client) = proposal("sc-ord-0001");
    let (newer, _newer_client) = proposal("sc-ord-0002");
    runtime().block_on(async {
        opened_with_drafts(
            &fixture,
            &shared,
            &[("sc-ord-0001", "sample-a"), ("sc-ord-0002", "sample-a")],
        )
        .await;
        assert_eq!(
            crate::proposal_standing(&repositories, &older).await,
            Ok(ProposalStanding::NotCurrent)
        );
        assert_eq!(
            crate::proposal_standing(&repositories, &newer).await,
            Ok(ProposalStanding::Current)
        );
    });
}

#[test]
fn without_a_database_the_standing_is_an_error() {
    let repositories = SqliteRepositories::new(SharedDatabase::new());
    let (any, _client) = proposal("sc-ord-0001");
    let result = runtime().block_on(crate::proposal_standing(&repositories, &any));
    let _error = result.expect_err("DB 없음");
}
