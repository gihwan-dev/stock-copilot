#[cfg(test)]
mod tests {
    use application::{
        CollectionConditions, CollectionPhase, CollectionTarget, DART_DAILY_CALL_LIMIT,
        DartCallCount, DartDailyUsage, DartKeyState, DartQuotaLevel, FomcDay, collection_cadence,
        fomc_day,
    };
    use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};

    fn utc(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    const DECEMBER_9_2026_UTC_NOON: i64 = 1_796_817_600;
    const HOUR: i64 = 3_600;

    #[test]
    fn decision_days_are_scheduled_on_the_us_eastern_date() {
        assert_eq!(fomc_day(utc(DECEMBER_9_2026_UTC_NOON)), FomcDay::Scheduled);
        assert_eq!(
            fomc_day(utc(DECEMBER_9_2026_UTC_NOON + 16 * HOUR)),
            FomcDay::Scheduled
        );
        assert_eq!(
            fomc_day(utc(DECEMBER_9_2026_UTC_NOON + 18 * HOUR)),
            FomcDay::Regular
        );
        assert_eq!(
            fomc_day(utc(DECEMBER_9_2026_UTC_NOON - 24 * HOUR)),
            FomcDay::Regular
        );
        assert_eq!(fomc_day(utc(1_826_452_800)), FomcDay::Scheduled);
        assert_eq!(fomc_day(utc(1_824_638_400)), FomcDay::Regular);
    }

    #[test]
    fn scheduled_fomc_day_shortens_the_central_bank_feed_in_the_us_session() {
        let conditions = |fomc| CollectionConditions {
            phase: CollectionPhase::UsSession,
            fomc,
            dart_key: DartKeyState::Configured,
            dart_usage: DartDailyUsage::new(DartCallCount::new(0), DART_DAILY_CALL_LIMIT),
        };
        assert_ne!(
            collection_cadence(
                CollectionTarget::CentralBankRss,
                &conditions(fomc_day(utc(DECEMBER_9_2026_UTC_NOON)))
            ),
            collection_cadence(
                CollectionTarget::CentralBankRss,
                &conditions(FomcDay::Regular)
            )
        );
    }

    #[test]
    fn dart_daily_limit_doubles_the_interval_from_half_usage() {
        assert_eq!(*DART_DAILY_CALL_LIMIT.as_u32(), 20_000);
        assert_eq!(
            DartDailyUsage::new(DartCallCount::new(9_999), DART_DAILY_CALL_LIMIT).level(),
            DartQuotaLevel::BelowHalf
        );
        assert_eq!(
            DartDailyUsage::new(DartCallCount::new(10_000), DART_DAILY_CALL_LIMIT).level(),
            DartQuotaLevel::HalfOrMore
        );
        assert_eq!(
            DartDailyUsage::new(DartCallCount::new(20_000), DART_DAILY_CALL_LIMIT).level(),
            DartQuotaLevel::Exhausted
        );
    }
}
