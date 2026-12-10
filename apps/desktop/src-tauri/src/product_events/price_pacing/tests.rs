use super::{PRICE_TICK_INTERVAL, PriceTickPacing, TickAdmission};
use application::Clock;
use domain::{Nanosecond, OffsetSeconds, Timestamp, UnixSeconds};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

struct MovableClock(AtomicI64);

impl Clock for MovableClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(self.0.load(Ordering::SeqCst)),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }
}

fn pacing_at(start: i64) -> (Arc<MovableClock>, PriceTickPacing) {
    let clock = Arc::new(MovableClock(AtomicI64::new(start)));
    let shared: Arc<dyn Clock> = Arc::<MovableClock>::clone(&clock);
    let pacing = PriceTickPacing::new(shared, PRICE_TICK_INTERVAL);
    (clock, pacing)
}

#[test]
fn a_burst_of_ticks_emits_one_leading_and_one_trailing_delivery() {
    let (_clock, pacing) = pacing_at(1_000);
    let admissions: Vec<TickAdmission> = (0_u8..50_u8).map(|_tick| pacing.admit()).collect();

    assert_eq!(admissions.first(), Some(&TickAdmission::Now));
    assert_eq!(
        admissions.get(1),
        Some(&TickAdmission::After(PRICE_TICK_INTERVAL))
    );
    assert!(
        admissions
            .iter()
            .skip(2)
            .all(|admission| *admission == TickAdmission::Skip)
    );
}

#[test]
fn a_continuous_tick_stream_stays_within_one_delivery_per_interval() {
    let start = 1_000;
    let seconds = 60;
    let (clock, pacing) = pacing_at(start);
    let mut deliveries = 0_usize;
    let mut trailing_due: Option<i64> = None;

    for second in 0..=seconds {
        let now = start + second;
        clock.0.store(now, Ordering::SeqCst);
        if trailing_due.is_some_and(|due| due <= now) {
            pacing.fire();
            deliveries += 1;
            trailing_due = None;
        }
        for _tick in 0_u8..20_u8 {
            match pacing.admit() {
                TickAdmission::Now => deliveries += 1,
                TickAdmission::After(wait) => {
                    let wait_seconds = i64::try_from(wait.as_secs()).expect("대기 초");
                    trailing_due = Some(now + wait_seconds);
                }
                TickAdmission::Skip => {}
            }
        }
    }

    let interval = i64::try_from(PRICE_TICK_INTERVAL.as_secs()).expect("간격 초");
    let ceiling = usize::try_from(seconds.div_euclid(interval) + 1).expect("상한");
    assert!(
        deliveries <= ceiling,
        "{deliveries}회 전달됐는데 상한은 {ceiling}회다"
    );
    assert!(deliveries * 2 >= ceiling, "{deliveries}회만 전달됐다");
}

#[test]
fn a_tick_after_a_quiet_interval_is_delivered_immediately() {
    let (clock, pacing) = pacing_at(1_000);
    assert_eq!(pacing.admit(), TickAdmission::Now);
    clock.0.store(1_002, Ordering::SeqCst);
    assert_eq!(pacing.admit(), TickAdmission::After(Duration::from_secs(3)));
    clock.0.store(1_005, Ordering::SeqCst);
    pacing.fire();
    clock.0.store(1_011, Ordering::SeqCst);
    assert_eq!(pacing.admit(), TickAdmission::Now);
}

#[test]
fn a_clock_that_moves_backwards_does_not_silence_ticks() {
    let (clock, pacing) = pacing_at(1_000);
    assert_eq!(pacing.admit(), TickAdmission::Now);
    clock.0.store(900, Ordering::SeqCst);
    assert_eq!(pacing.admit(), TickAdmission::Now);
}
