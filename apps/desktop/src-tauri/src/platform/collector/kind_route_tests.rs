use super::{DartReadiness, KindRoute, kind_route};
use application::{DART_DAILY_CALL_LIMIT, DartCallCount, DartDailyUsage, DartQuotaLevel};

fn level(calls: u32) -> DartQuotaLevel {
    DartDailyUsage::new(DartCallCount::new(calls), DART_DAILY_CALL_LIMIT).level()
}

#[test]
fn kind_yields_to_a_ready_dart_only_while_dart_has_daily_quota() {
    assert_eq!(
        kind_route(DartReadiness::Ready, level(0)),
        KindRoute::YieldToDart
    );
    assert_eq!(
        kind_route(DartReadiness::Ready, level(10_000)),
        KindRoute::YieldToDart
    );
    assert_eq!(
        kind_route(DartReadiness::Ready, level(20_000)),
        KindRoute::Collect
    );
    for calls in [0, 10_000, 20_000] {
        assert_eq!(
            kind_route(DartReadiness::NotReady, level(calls)),
            KindRoute::Collect
        );
    }
}
