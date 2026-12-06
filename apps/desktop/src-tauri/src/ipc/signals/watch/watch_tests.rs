use super::{UnheldInputArgs, check_unheld_watch};
use crate::ipc::signals::{UiBuyCondition, UiMarketState};
use domain::{
    AdjustmentBasis, Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime, Currency,
    DisclosureReading, InstrumentId, Nanosecond, NumericInput, OffsetSeconds, Ohlcv, Price,
    PriceAdjustment, Quantity, Timestamp, UnixSeconds,
};

fn at_day(day: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(day.saturating_mul(86_400).saturating_sub(32_400)),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn bars(id: &str, close_of: impl Fn(i64) -> i64) -> Vec<Candle> {
    let observed = at_day(40);
    (0_i64..30_i64)
        .map(|index| {
            let close = Price::parse(
                &NumericInput::try_new(&close_of(index).to_string()).expect("숫자"),
                Currency::Krw,
            )
            .expect("가격");
            Candle::try_new(
                InstrumentId::try_new(id).expect("종목"),
                CandleTime::try_new(at_day(index), CandlePeriod::Daily).expect("봉 시각"),
                PriceAdjustment::Adjusted(AdjustmentBasis::new(observed)),
                Ohlcv::try_new(
                    close,
                    close,
                    close,
                    close,
                    Quantity::parse(&NumericInput::try_new("13").expect("숫자")).expect("수량"),
                )
                .expect("봉"),
                CandleObservation::new(observed, CandleStatus::Finalized),
            )
            .expect("일봉")
        })
        .collect()
}

fn outperforms(instrument: &str, own: &[Candle], benchmark: &[Candle]) -> bool {
    check_unheld_watch(&UnheldInputArgs {
        instrument_id: &InstrumentId::try_new(instrument).expect("종목"),
        market: UiMarketState::Closed,
        candles: own,
        benchmark,
        disclosures: DisclosureReading::Read(&[]),
        now: at_day(40),
    })
    .met_conditions
    .contains(&UiBuyCondition::IndexOutperformance)
}

#[test]
fn watchlist_card_compares_the_stock_with_the_market_index_not_with_itself() {
    let rising = bars("watch-a", |index| index.saturating_add(100));
    let flat_index = bars("index-kr", |_index| 100);
    assert!(outperforms("watch-a", &rising, &flat_index));
    assert!(!outperforms("watch-b", &rising, &rising));
    assert!(!outperforms("watch-c", &rising, &[]));
}
