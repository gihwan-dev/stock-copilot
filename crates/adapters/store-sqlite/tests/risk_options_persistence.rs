#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use application::{Clock, OrderRateRepository, SecretValue, SettingsRepository};
    use domain::{
        ExcludedSecurityType, Exclusions, HourlyOrderLimit, HoursPermissionState, InvestorProfile,
        Nanosecond, NonCommonShareExclusion, OffsetSeconds, OrderCount, OrderPermission,
        ProposalLifetime, RiskAppetite, RiskSettings, SavedMarketOrderSetting, SpanSeconds,
        Timestamp, UnixSeconds, WeightCaps,
    };
    use store_sqlite::{
        Database, DatabasePath, SettingsStore, SharedDatabase, SqliteRepositories,
        store_hourly_limit,
    };

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    struct FixedClock(Timestamp);

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    fn timestamp() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_760_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn temp_db_path(label: &str) -> PathBuf {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = PathBuf::from("../../../target/risk-options-persistence")
            .join(format!("{}-{label}-{id}", std::process::id()));
        let _removed = std::fs::remove_dir_all(&dir);
        let _created = std::fs::create_dir_all(&dir);
        dir.join("store.db")
    }

    fn test_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("런타임")
    }

    #[test]
    fn sqlite_settings_round_trip_non_common_exclusion_and_proposal_lifetime() {
        let path = temp_db_path("roundtrip");
        let runtime = test_runtime();
        let key = SecretValue::new(vec![42_u8; 32]);
        let clock = FixedClock(timestamp());
        let database =
            Database::open(&DatabasePath::new(path.clone()), &key, &clock).expect("열기");
        let store = SettingsStore::new(&database);

        let exclusions = Exclusions::try_new(Vec::new(), vec![ExcludedSecurityType::Etf])
            .expect("제외")
            .with_non_common_shares(NonCommonShareExclusion::Exclude);
        let profile = InvestorProfile::default().with_exclusions(exclusions);
        runtime
            .block_on(store.store_profile(&profile))
            .expect("프로필 저장");

        let five_min = ProposalLifetime::try_new(SpanSeconds::new(300)).expect("5분");
        let risk = RiskSettings::new(
            OrderPermission::Disabled,
            SavedMarketOrderSetting::Disabled,
            HoursPermissionState::Disabled,
            WeightCaps::default(),
            RiskAppetite::Neutral,
        )
        .with_proposal_lifetime(five_min);
        runtime
            .block_on(store.store_risk_settings(&risk))
            .expect("위험 설정 저장");

        let loaded_profile = runtime
            .block_on(store.profile())
            .expect("프로필 읽기")
            .expect("저장됨");
        assert_eq!(
            loaded_profile.exclusions().non_common_shares(),
            NonCommonShareExclusion::Exclude
        );
        let loaded_risk = runtime
            .block_on(store.risk_settings())
            .expect("위험 설정 읽기")
            .expect("저장됨");
        assert_eq!(loaded_risk.proposal_lifetime(), five_min);

        let updated_profile = loaded_profile.with_risk_appetite(RiskAppetite::Conservative);
        runtime
            .block_on(store.store_profile(&updated_profile))
            .expect("프로필 재저장");
        assert_eq!(
            runtime
                .block_on(store.risk_settings())
                .expect("만료 시간 유지")
                .expect("저장됨")
                .proposal_lifetime(),
            five_min
        );

        runtime.block_on(database.close()).expect("닫기");
        if let Some(parent) = path.parent() {
            let _removed = std::fs::remove_dir_all(parent);
        }
    }

    #[test]
    fn sqlite_repositories_store_hourly_limit_round_trips_through_order_rate_repository() {
        let path = temp_db_path("hourly-limit");
        let runtime = test_runtime();
        let key = SecretValue::new(vec![43_u8; 32]);
        let clock = FixedClock(timestamp());
        let database =
            Database::open(&DatabasePath::new(path.clone()), &key, &clock).expect("열기");
        let shared = SharedDatabase::new();
        let repositories = SqliteRepositories::new(shared.clone());

        runtime.block_on(async {
            assert!(shared.install(database).await.is_none());
            assert_eq!(repositories.hourly_limit().await.expect("초기값"), None);
            let limit = HourlyOrderLimit::try_new(OrderCount::new(5)).expect("5건");
            store_hourly_limit(&repositories, limit)
                .await
                .expect("상한 저장");
            assert_eq!(
                repositories.hourly_limit().await.expect("저장된 상한"),
                Some(limit)
            );
        });

        if let Some(parent) = path.parent() {
            let _removed = std::fs::remove_dir_all(parent);
        }
    }
}
