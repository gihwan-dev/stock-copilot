use application::{ProposalRepository, RetryDelay, SystemFailure};
use domain::{
    AccountId, AdjustmentBasis, BrokerOrderId, Candle, CandleObservation, CandlePeriod,
    CandleStatus, CandleTime, ClientOrderId, CommonShare, Currency, DisplayInstrumentName, Draft,
    DraftRestoreEvidence, EstimateContext, EstimateRestoreEvidence, EstimateTask, Horizon,
    HorizonSelection, HoursPermission, HoursPermissionState, InstrumentId, ListingStatus,
    LocalSubmissionResult, MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType,
    Nanosecond, NumericInput, OffsetSeconds, Ohlcv, OrderIntent, OrderSide, OrderTerms, Price,
    PriceAdjustment, Proposal, ProposalId, ProposalLifetime, ProposalPriceRange, Quantity,
    RiskAppetite, SpanSeconds, Symbol, TimeInterval, Timestamp, UnixSeconds, UsOrderPrice,
    Volatility, WholeOrderQuantity,
};

use crate::tests::{Fixture, clock, key, runtime, timestamp};
use crate::{Database, DatabasePath, SharedDatabase, SqliteRepositories, sql};

fn ts(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn us_price(raw: &str) -> Price {
    Price::parse(
        &NumericInput::try_new(raw).expect("가격입력"),
        Currency::Usd,
    )
    .expect("가격")
}

fn qty(raw: &str) -> Quantity {
    Quantity::parse(&NumericInput::try_new(raw).expect("수량입력")).expect("수량")
}

fn ts_offset(seconds: i64, offset: i32) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(offset),
    )
    .expect("시각")
}

fn at_us(day: i64) -> Timestamp {
    ts_offset(
        1_767_225_600_i64.saturating_add(day.saturating_mul(86_400)),
        -18_000,
    )
}

fn shifted_us(day: i64, secs: i64) -> Timestamp {
    ts_offset(
        1_767_225_600_i64
            .saturating_add(day.saturating_mul(86_400))
            .saturating_add(secs),
        -18_000,
    )
}

fn us_master(id: &str, symbol: &str) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("NASDAQ").expect("시장"),
        symbol: Symbol::try_new(symbol).expect("종목"),
        instrument_id: InstrumentId::try_new(id).expect("식별자"),
        name: DisplayInstrumentName::try_new("예시기업").expect("종목명"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("ETF").expect("유형")),
        currency: Currency::Usd,
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: None,
        observed_at: at_us(61),
    })
    .expect("마스터")
}

fn us_candles(id: &str) -> Vec<Candle> {
    let inst = InstrumentId::try_new(id).expect("식별자");
    let basis = AdjustmentBasis::new(ts(1_767_225_600_i64.saturating_add(70_i64 * 86_400)));
    (0_i64..61_i64)
        .map(|day| {
            let at_day = ts(1_767_225_600_i64.saturating_add(day.saturating_mul(86_400)));
            let value = if day % 2 == 0 {
                us_price("100")
            } else {
                us_price("103")
            };
            Candle::try_new(
                inst.clone(),
                CandleTime::try_new(at_day, CandlePeriod::Daily).expect("시각"),
                PriceAdjustment::Adjusted(basis),
                Ohlcv::try_new(value, value, value, value, qty("10")).expect("ohlcv"),
                CandleObservation::new(
                    ts(1_767_225_600_i64.saturating_add(70_i64 * 86_400)),
                    CandleStatus::Finalized,
                ),
            )
            .expect("봉")
        })
        .collect()
}

fn build_draft(
    master: &MasterInstrument,
    proposal_id: &str,
    account_id: i64,
) -> (Proposal<Draft>, DraftRestoreEvidence) {
    let candles = us_candles(master.row().instrument_id.as_str());
    let volatility = Volatility::calculate(&candles).expect("변동성");
    let ref_at = shifted_us(61, 21_600);
    let task_at = shifted_us(61, 21_601);
    let card_at = shifted_us(61, 21_602);
    let reference = master
        .price_observation_for(OrderSide::Buy, us_price("100"), ref_at)
        .expect("기준가");
    let task = EstimateTask::create(
        EstimateContext::new(reference, task_at),
        volatility,
        Horizon::new(HorizonSelection::FewDays),
        HoursPermission::default(),
        RiskAppetite::Neutral,
    )
    .expect("추정작업");
    let stored_estimate = EstimateRestoreEvidence {
        master: master.row().clone(),
        side: OrderSide::Buy,
        candles,
        reference_price: us_price("100"),
        reference_at: ref_at,
        task_at,
        horizon: Horizon::new(HorizonSelection::FewDays),
        permission: HoursPermissionState::Disabled,
        appetite: RiskAppetite::Neutral,
    }
    .capture(&task, master)
    .expect("추정증거");
    let card = master
        .price_observation_for(OrderSide::Buy, us_price("100"), card_at)
        .expect("카드가");
    let range =
        ProposalPriceRange::from_estimate_task(task.range_facts(), card.clone()).expect("가격범위");
    let pid = ProposalId::new(ClientOrderId::try_new(proposal_id).expect("주문키"));
    let terms = OrderTerms::UsLimit {
        side: OrderSide::Buy,
        quantity: WholeOrderQuantity::try_new(qty("2")).expect("수량"),
        price: UsOrderPrice::try_new(us_price("100")).expect("지정가"),
    };
    let intent = OrderIntent::new(
        AccountId::new(account_id),
        card.instrument().clone(),
        pid.as_client_order_id().clone(),
        terms,
    )
    .expect("의도");
    let lifetime = ProposalLifetime::try_new(SpanSeconds::new(300)).expect("유효기간");
    let proposal = Proposal::new(pid, intent, card_at, range, lifetime).expect("제안");
    let evidence =
        DraftRestoreEvidence::capture(&proposal, stored_estimate, master, lifetime, &card)
            .expect("초안증거");
    (proposal, evidence)
}

#[test]
fn prepared_submission_queries_fail_on_missing_draft_or_master_and_closed_store() {
    let closed = SqliteRepositories::new(SharedDatabase::new());
    let window = TimeInterval::try_new(ts(100), ts(200)).expect("구간");
    let account = AccountId::new(7);
    let _err = runtime()
        .block_on(crate::load_prepared_submissions(&closed, &account, window))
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
                let _outcomes_audit = connection.prepare(sql::audit::SUBMISSION_OUTCOMES)?;
                let _prepared_draft =
                    connection.prepare(sql::signals::LATEST_DRAFT_EVIDENCE_BY_ID)?;
                Ok(())
            })
            .await
            .expect("SQL 준비");
        assert!(shared.install(database).await.is_none());

        let loaded = crate::load_prepared_submissions(&repositories, &account, window)
            .await
            .expect("빈 조회");
        assert_eq!(loaded, []);

        let now = timestamp();
        let proposal = ProposalId::new(ClientOrderId::try_new("sc-ord-no-draft").expect("주문키"));
        let client = proposal.as_client_order_id().clone();
        let _committed = crate::commit_prepared_submission(&repositories, &proposal, &client, now)
            .await
            .expect("커밋");
        let around_now = TimeInterval::try_new(
            ts(now.utc_seconds().as_i64().saturating_sub(60)),
            ts(now.utc_seconds().as_i64().saturating_add(60)),
        )
        .expect("구간");
        let missing_err = crate::load_prepared_submissions(&repositories, &account, around_now)
            .await
            .expect_err("초안 없는 준비 기록은 InvalidData 오류여야 한다");
        assert_eq!(missing_err.failure(), SystemFailure::InvalidData);
    });
}

async fn seed_account_and_outcome_submissions(
    repositories: &SqliteRepositories,
    master: &MasterInstrument,
    now: Timestamp,
) -> BrokerOrderId {
    let drafts = [
        build_draft(master, "sc-ord-rej", 7),
        build_draft(master, "sc-ord-acc", 7),
        build_draft(master, "sc-ord-other", 99),
    ];
    for (idx, (proposal, evidence)) in drafts.iter().enumerate() {
        repositories
            .store_draft(proposal, evidence, master)
            .await
            .expect("초안 저장");
        let offset = i64::try_from(idx).expect("인덱스");
        let at = ts(now.utc_seconds().as_i64().saturating_add(offset));
        let _committed = crate::commit_prepared_submission(
            repositories,
            proposal.id(),
            proposal.id().as_client_order_id(),
            at,
        )
        .await
        .expect("준비 커밋");
    }
    let broker_id = BrokerOrderId::try_new("ord-acc-1").expect("브로커ID");
    let outcomes = [
        (
            drafts[0].0.id().as_client_order_id(),
            5_i64,
            LocalSubmissionResult::Unknown,
        ),
        (
            drafts[0].0.id().as_client_order_id(),
            6_i64,
            LocalSubmissionResult::Rejected,
        ),
        (
            drafts[1].0.id().as_client_order_id(),
            7_i64,
            LocalSubmissionResult::Accepted(broker_id.clone()),
        ),
    ];
    for (client_id, offset, result) in outcomes {
        let _saved = crate::record_submission_outcome(
            repositories,
            client_id,
            ts(now.utc_seconds().as_i64().saturating_add(offset)),
            &result,
        )
        .await
        .expect("결과 기록");
    }
    broker_id
}

#[test]
fn load_prepared_submissions_filters_by_account_and_restores_persisted_outcomes() {
    let fixture = Fixture::new();
    let shared = SharedDatabase::new();
    let repositories = SqliteRepositories::new(shared.clone());
    let master = us_master("us-aapl", "AAPL");
    runtime().block_on(async {
        let database =
            Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
        crate::SignalStore::new(&database)
            .save_master(&master)
            .await
            .expect("마스터 저장");
        assert!(shared.install(database).await.is_none());

        let now = timestamp();
        let broker_id = seed_account_and_outcome_submissions(&repositories, &master, now).await;
        let window = TimeInterval::try_new(
            ts(now.utc_seconds().as_i64().saturating_sub(60)),
            ts(now.utc_seconds().as_i64().saturating_add(60)),
        )
        .expect("구간");
        let account7 = crate::load_prepared_submissions(&repositories, &AccountId::new(7), window)
            .await
            .expect("계좌7 조회");
        assert_eq!(account7.len(), 2);
        let restored_rej = account7
            .iter()
            .find(|row| row.client_order_id.as_str() == "sc-ord-rej")
            .expect("거절 행");
        assert_eq!(restored_rej.result, LocalSubmissionResult::Rejected);
        let restored_acc = account7
            .iter()
            .find(|row| row.client_order_id.as_str() == "sc-ord-acc")
            .expect("접수 행");
        assert_eq!(
            restored_acc.result,
            LocalSubmissionResult::Accepted(broker_id)
        );

        let account99 =
            crate::load_prepared_submissions(&repositories, &AccountId::new(99), window)
                .await
                .expect("계좌99 조회");
        assert_eq!(account99.len(), 1);
        assert_eq!(account99[0].client_order_id.as_str(), "sc-ord-other");
        assert_eq!(account99[0].result, LocalSubmissionResult::Unknown);

        {
            let guard = shared.read().await;
            let db = guard.as_ref().expect("db");
            let _deleted_master = db
                .write(|tx| tx.execute(sql::order_ledger_tests::DELETE_SIGNAL_MASTER, ["us-aapl"]))
                .await
                .expect("마스터 삭제");
        }
        let missing_master =
            crate::load_prepared_submissions(&repositories, &AccountId::new(7), window)
                .await
                .expect_err("마스터 유실은 InvalidData 오류여야 한다");
        assert_eq!(missing_master.failure(), SystemFailure::InvalidData);
    });
}

#[test]
fn load_prepared_submissions_preserves_database_read_error_classification() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

    let window = TimeInterval::try_new(ts(100), ts(200)).expect("구간");
    let account = AccountId::new(7);

    let auth_fixture = Fixture::new();
    let auth_shared = SharedDatabase::new();
    let auth_repos = SqliteRepositories::new(auth_shared.clone());
    runtime().block_on(async {
        let database = Database::open(&DatabasePath::new(auth_fixture.path()), &key(), &clock())
            .expect("열기");
        database
            .reader
            .lock()
            .await
            .authorizer(Some(|context: AuthContext<'_>| {
                if let AuthAction::Read {
                    table_name: "signal_masters",
                    ..
                } = context.action
                {
                    Authorization::Deny
                } else {
                    Authorization::Allow
                }
            }))
            .expect("권한 훅 설치");
        assert!(auth_shared.install(database).await.is_none());

        let denied = crate::load_prepared_submissions(&auth_repos, &account, window)
            .await
            .expect_err("SQLITE_AUTH는 PermissionDenied로 보존되어야 한다");
        assert_eq!(denied.failure(), SystemFailure::PermissionDenied);
    });

    let busy_fixture = Fixture::new();
    let busy_shared = SharedDatabase::new();
    let busy_repos = SqliteRepositories::new(busy_shared.clone());
    runtime().block_on(async {
        let database = Database::open(&DatabasePath::new(busy_fixture.path()), &key(), &clock())
            .expect("열기");
        database
            .reader
            .lock()
            .await
            .progress_handler(1, Some(|| true))
            .expect("중단 훅 설치");
        assert!(busy_shared.install(database).await.is_none());

        let unavailable = crate::load_prepared_submissions(&busy_repos, &account, window)
            .await
            .expect_err("SQLITE_INTERRUPT는 Unavailable로 보존되어야 한다");
        assert_eq!(
            unavailable.failure(),
            SystemFailure::Unavailable(RetryDelay::Unknown)
        );
    });
}
