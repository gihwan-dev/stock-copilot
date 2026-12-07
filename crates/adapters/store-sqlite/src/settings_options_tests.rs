use crate::estimates::codec::{Decoder, Encoder, put_appetite, put_ratio};
use crate::signals::context_codec::{
    put_classifications, put_hours_permission, put_investor_profile, put_policy,
    take_classifications, take_policy,
};
use crate::sql::{audit as audit_sql, settings as settings_sql};
use crate::tests::{Fixture, clock, key, runtime};
use crate::{AuditStore, Database, DatabasePath, OrderRateStore, SettingsStore};
use application::{
    AuditIntegrity, AuditLog, ChangeRiskSettings, DeliveryReport, EventBusBuilder,
    OrderRateRepository, RiskAudit, RiskChangeConfirmation, RiskSettingsChangeOutcome,
    SettingsRepository,
};
use domain::{
    CommonShare, ExcludedSecurityType, Exclusions, HistoricalClassifications,
    HistoricalSecurityType, HourlyOrderLimit, HoursPermissionState, InvestorProfile, Market,
    NonCommonShareExclusion, OrderCount, OrderPermission, Policy, ProposalLifetime, RiskAppetite,
    RiskSettings, SavedMarketOrderSetting, SpanSeconds, Symbol, WeightCaps,
};
use testkit_ports::ScriptedPresence;

fn limit(count: u32) -> HourlyOrderLimit {
    HourlyOrderLimit::try_new(OrderCount::new(count)).expect("상한")
}

fn lifetime(seconds: u64) -> ProposalLifetime {
    ProposalLifetime::try_new(SpanSeconds::new(seconds)).expect("유효 시간")
}

fn risk_with(seconds: u64, hourly: u32) -> RiskSettings {
    RiskSettings::new(
        OrderPermission::Disabled,
        SavedMarketOrderSetting::Disabled,
        HoursPermissionState::Disabled,
        WeightCaps::default(),
        RiskAppetite::Neutral,
    )
    .with_proposal_lifetime(lifetime(seconds))
    .with_hourly_order_limit(limit(hourly))
}

#[test]
fn non_common_lifetime_and_hourly_limit_persist_across_reopen() {
    let fixture = Fixture::new();
    let path = DatabasePath::new(fixture.path());
    let rt = runtime();
    let db = Database::open(&path, &key(), &clock()).expect("열기");
    let store = SettingsStore::new(&db);
    let exclusions = Exclusions::try_new(Vec::new(), vec![ExcludedSecurityType::Etf])
        .expect("제외")
        .with_non_common_shares(NonCommonShareExclusion::Exclude);
    let profile = InvestorProfile::default().with_exclusions(exclusions);
    rt.block_on(store.store_profile(&profile))
        .expect("프로필 저장");
    rt.block_on(store.store_risk_settings(&risk_with(300, 3)))
        .expect("위험 저장");
    assert_eq!(
        rt.block_on(OrderRateStore::new(&db).hourly_limit())
            .expect("속도 조회"),
        Some(limit(3))
    );
    rt.block_on(db.close()).expect("닫기");

    let reopened = Database::open(&path, &key(), &clock()).expect("재열기");
    let reopened_store = SettingsStore::new(&reopened);
    let loaded_profile = rt
        .block_on(reopened_store.profile())
        .expect("프로필 읽기")
        .expect("저장된 프로필");
    assert_eq!(
        loaded_profile.exclusions().non_common_shares(),
        NonCommonShareExclusion::Exclude
    );
    let loaded_risk = rt
        .block_on(reopened_store.risk_settings())
        .expect("위험 읽기")
        .expect("저장된 위험");
    assert_eq!(loaded_risk.proposal_lifetime(), lifetime(300));
    assert_eq!(loaded_risk.hourly_order_limit(), limit(3));
    assert_eq!(
        rt.block_on(OrderRateStore::new(&reopened).hourly_limit())
            .expect("재열기 속도"),
        Some(limit(3))
    );
    rt.block_on(reopened_store.store_risk_settings(&risk_with(600, 10)))
        .expect("기본 복귀");
    rt.block_on(reopened.close()).expect("재닫기");

    let final_db = Database::open(&path, &key(), &clock()).expect("최종 열기");
    assert_eq!(
        rt.block_on(OrderRateStore::new(&final_db).hourly_limit())
            .expect("기본 속도"),
        Some(limit(10))
    );
    assert_eq!(
        rt.block_on(SettingsStore::new(&final_db).risk_settings())
            .expect("최종 위험")
            .expect("있음")
            .hourly_order_limit(),
        limit(10)
    );
    rt.block_on(final_db.close()).expect("최종 닫기");
}

#[test]
fn legacy_v1_settings_payloads_decode_with_safe_defaults() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    let rt = runtime();
    let mut legacy_risk = Encoder::new();
    legacy_risk.push("disabled");
    legacy_risk.push("disabled");
    put_hours_permission(&mut legacy_risk, HoursPermissionState::Disabled);
    let caps = WeightCaps::default();
    put_ratio(&mut legacy_risk, caps.instrument_cap().as_ratio());
    put_ratio(&mut legacy_risk, caps.instrument_warning().as_ratio());
    put_ratio(&mut legacy_risk, caps.sector_cap().as_ratio());
    put_appetite(&mut legacy_risk, RiskAppetite::Neutral);
    let risk_payload = legacy_risk.finish();

    let mut legacy_profile = Encoder::new();
    put_investor_profile(&mut legacy_profile, &InvestorProfile::default());
    let profile_payload = legacy_profile.finish();

    rt.block_on(db.write(move |tx| {
        tx.execute(
            settings_sql::UPSERT,
            rusqlite::params!["risk_settings", 1_i64, risk_payload],
        )?;
        tx.execute(
            settings_sql::UPSERT,
            rusqlite::params!["investor_profile", 1_i64, profile_payload],
        )?;
        Ok(())
    }))
    .expect("구버전 삽입");

    let store = SettingsStore::new(&db);
    let decoded_risk = rt
        .block_on(store.risk_settings())
        .expect("위험 복원")
        .expect("있음");
    assert_eq!(
        decoded_risk.proposal_lifetime(),
        ProposalLifetime::default()
    );
    assert_eq!(
        decoded_risk.hourly_order_limit(),
        HourlyOrderLimit::default()
    );
    let decoded_profile = rt
        .block_on(store.profile())
        .expect("프로필 복원")
        .expect("있음");
    assert_eq!(
        decoded_profile.exclusions().non_common_shares(),
        NonCommonShareExclusion::Include
    );
    rt.block_on(db.close()).expect("닫기");
}

fn audit_kinds(rt: &tokio::runtime::Runtime, db: &Database) -> Vec<String> {
    rt.block_on(db.read(|conn| {
        let mut stmt = conn.prepare(audit_sql::ALL)?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(2))?;
        rows.collect::<Result<Vec<_>, _>>()
    }))
    .expect("감사 조회")
}

#[test]
fn change_risk_settings_with_audit_syncs_order_rate_and_records_relaxation() {
    let fixture = Fixture::new();
    let db = Database::open(&DatabasePath::new(fixture.path()), &key(), &clock()).expect("열기");
    let rt = runtime();
    let settings = SettingsStore::new(&db);
    let audit = AuditStore::new(&db);
    let now = clock();
    let events = EventBusBuilder::default().build();
    let presence = ScriptedPresence::new(
        [],
        [
            RiskChangeConfirmation::Denied,
            RiskChangeConfirmation::Confirmed,
        ],
    );
    let use_case =
        ChangeRiskSettings::with_audit(&settings, &presence, &events, RiskAudit::new(&audit, &now));
    assert_eq!(
        rt.block_on(use_case.execute(risk_with(300, 3)))
            .expect("축소 저장"),
        RiskSettingsChangeOutcome::Changed(DeliveryReport::default())
    );
    assert_eq!(
        rt.block_on(use_case.execute(risk_with(300, 10)))
            .expect("완화 거부"),
        RiskSettingsChangeOutcome::Denied
    );
    assert_eq!(
        rt.block_on(OrderRateStore::new(&db).hourly_limit())
            .expect("거부 후 유지"),
        Some(limit(3))
    );
    assert_eq!(
        rt.block_on(use_case.execute(risk_with(300, 10)))
            .expect("완화 승인"),
        RiskSettingsChangeOutcome::Changed(DeliveryReport::default())
    );
    assert_eq!(
        rt.block_on(OrderRateStore::new(&db).hourly_limit())
            .expect("승인 후 반영"),
        Some(limit(10))
    );
    assert_eq!(
        rt.block_on(audit.verify()).expect("무결성"),
        AuditIntegrity::Verified
    );
    assert_eq!(
        audit_kinds(&rt, &db),
        vec![
            String::from("risk_change_confirmation_recorded"),
            String::from("risk_change_confirmation_recorded"),
            String::from("risk_settings_changed"),
        ]
    );
    rt.block_on(db.close()).expect("닫기");
}

#[test]
fn context_codec_round_trips_non_common_policy_and_common_share_facts() {
    let exclusions = Exclusions::try_new(Vec::new(), Vec::new())
        .expect("제외")
        .with_non_common_shares(NonCommonShareExclusion::Exclude);
    let policy = Policy::new(InvestorProfile::default().with_exclusions(exclusions));
    let mut policy_out = Encoder::new();
    put_policy(&mut policy_out, &policy);
    let policy_raw = policy_out.finish();
    let mut policy_in = Decoder::new(&policy_raw);
    let decoded_policy = take_policy(&mut policy_in).expect("정책 복원");
    policy_in.finish().expect("정책 끝");
    assert_eq!(
        decoded_policy.profile().exclusions().non_common_shares(),
        NonCommonShareExclusion::Exclude
    );

    let classifications = HistoricalClassifications {
        sectors: Vec::new(),
        security: vec![
            HistoricalSecurityType {
                market: Market::Kr,
                symbol: Symbol::try_new("005930").expect("보통주"),
                security_type: ExcludedSecurityType::Stock,
                common_share: Some(CommonShare::Common),
            },
            HistoricalSecurityType {
                market: Market::Kr,
                symbol: Symbol::try_new("005935").expect("우선주"),
                security_type: ExcludedSecurityType::Stock,
                common_share: Some(CommonShare::Other),
            },
            HistoricalSecurityType {
                market: Market::Kr,
                symbol: Symbol::try_new("000660").expect("구버전"),
                security_type: ExcludedSecurityType::Stock,
                common_share: None,
            },
        ],
    };
    let mut out = Encoder::new();
    put_classifications(&mut out, &classifications);
    let raw = out.finish();
    let mut input = Decoder::new(&raw);
    let decoded = take_classifications(&mut input).expect("분류 복원");
    input.finish().expect("분류 끝");
    assert_eq!(decoded, classifications);
}
