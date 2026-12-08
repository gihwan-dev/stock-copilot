use std::sync::Arc;

use application::{
    Clock, DataAvailability, InformationError, MacroFact, MacroObservation, MacroSeriesId,
    MacroSource, MacroUnit, MarketToolReads, MetricValue, OverviewItem, OverviewUnit, PortError,
    PortErrorKind, ReadEndpoint, RetryDelay, UnavailableCause, ValueProvenance,
};
use domain::{
    Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, KnownMarket, MarketIndicatorQuote,
    MasterCode, MonthNumber, Nanosecond, NumericInput, OffsetSeconds, Ratio, Timestamp,
    UnixSeconds,
};
use testkit_ports::scripted::{ScriptedBrokerRead, ScriptedMarketInfo};

use super::{BrokerMarketTools, ToolMacroSource};
use crate::ipc::state::BoxFuture;

fn now() -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(1_796_515_200_i64),
        Nanosecond::new(0_u32),
        OffsetSeconds::new(0_i32),
    )
    .expect("ts")
}

fn date(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::from_parts(
        CalendarYear::new(year),
        MonthNumber::new(month),
        DayNumber::new(day),
    )
    .expect("date")
}

fn number(raw: &str) -> NumericInput {
    NumericInput::try_new(raw).expect("num")
}

fn code(raw: &str) -> MasterCode {
    MasterCode::try_new(raw).expect("code")
}

fn ratio(raw: &str) -> Ratio {
    Ratio::parse(&number(raw)).expect("ratio")
}

fn obs(series: &str, day: u8, raw: &str, unit: MacroUnit, source: MacroSource) -> MacroObservation {
    let amount = Amount::parse(&AmountInput::new(raw)).expect("amount");
    MacroObservation::new(
        MacroSeriesId::try_new(series).expect("id"),
        MacroFact::new(
            MetricValue::new(amount),
            unit,
            date(2026_i32, 12, day),
            source,
        ),
    )
}

struct ScriptedMacro;

impl ToolMacroSource for ScriptedMacro {
    fn daily_values(
        &self,
        series: MacroSeriesId,
        _from: CalendarDate,
        _through: CalendarDate,
    ) -> BoxFuture<'_, Result<DataAvailability<Vec<MacroObservation>>, InformationError>> {
        let pct = MacroUnit::Percent;
        let rows = match series.as_str() {
            "UST_2Y" => vec![
                obs("UST_2Y", 3, "4.00", pct, MacroSource::UsTreasury),
                obs("UST_2Y", 4, "4.20", pct, MacroSource::UsTreasury),
            ],
            "UST_10Y" => vec![
                obs("UST_10Y", 3, "4.50", pct, MacroSource::UsTreasury),
                obs("UST_10Y", 4, "4.41", pct, MacroSource::UsTreasury),
            ],
            "ECOS_817Y002_01020000" => vec![
                obs(
                    "ECOS_817Y002_01020000",
                    3,
                    "2.80",
                    pct,
                    MacroSource::BokEcos,
                ),
                obs(
                    "ECOS_817Y002_01020000",
                    4,
                    "2.94",
                    pct,
                    MacroSource::BokEcos,
                ),
            ],
            "ECOS_817Y002_01021000" => vec![obs(
                "ECOS_817Y002_01021000",
                4,
                "3.15",
                pct,
                MacroSource::BokEcos,
            )],
            "ECOS_731Y001_0000001" => vec![obs(
                "ECOS_731Y001_0000001",
                4,
                "1395.5",
                MacroUnit::KrwPerUsd,
                MacroSource::BokEcos,
            )],
            _ => return Box::pin(std::future::ready(Ok(DataAvailability::NotConfigured))),
        };
        Box::pin(std::future::ready(Ok(DataAvailability::Available(rows))))
    }
}

struct MissingMacro;

impl ToolMacroSource for MissingMacro {
    fn daily_values(
        &self,
        _series: MacroSeriesId,
        _from: CalendarDate,
        _through: CalendarDate,
    ) -> BoxFuture<'_, Result<DataAvailability<Vec<MacroObservation>>, InformationError>> {
        Box::pin(std::future::ready(Ok(DataAvailability::NotConfigured)))
    }
}

fn unavailable_error(endpoint: ReadEndpoint) -> PortError {
    PortError::new(
        endpoint,
        application::HttpStatus::ServerError,
        PortErrorKind::Unavailable {
            cause: UnavailableCause::ServerError,
            retry: RetryDelay::Unknown,
        },
    )
}

fn script_minimal_broker(broker: &ScriptedBrokerRead, market: &ScriptedMarketInfo) {
    market.script_indicator_quotes().push(Ok(vec![
        MarketIndicatorQuote::from_response(code("KOSPI"), &number("2500.0"), None, now())
            .expect("kospi"),
    ]));
    market.script_indicator_candles().push(Ok(Vec::new()));
    market
        .script_fx_rate()
        .push(Err(unavailable_error(ReadEndpoint::FxRate)));
    broker.script_quotes().push(Ok(Vec::new()));
    for _ in [KnownMarket::Kr, KnownMarket::Us] {
        market
            .script_calendar()
            .push(Err(unavailable_error(ReadEndpoint::Calendar)));
    }
}

#[test]
fn market_overview_fetches_live_us_treasury_2y_and_10y_with_change_rates() {
    let clock: Arc<dyn Clock> = Arc::new(testkit_ports::SteppedClock::new(now()));
    let broker = Arc::new(ScriptedBrokerRead::default());
    let market = Arc::new(ScriptedMarketInfo::default());
    script_minimal_broker(&broker, &market);
    let tools = BrokerMarketTools::connected(Arc::<ScriptedBrokerRead>::clone(&broker))
        .with_market(Arc::<ScriptedMarketInfo>::clone(&market))
        .with_macro_series(Arc::new(ScriptedMacro))
        .with_clock(clock);

    let view = tauri::async_runtime::block_on(tools.market_overview())
        .expect("overview")
        .expect("view");
    let ust_2y = view
        .lines
        .iter()
        .find(|line| line.item == OverviewItem::UsTreasury2Y)
        .expect("2y");
    assert_eq!(ust_2y.unit, OverviewUnit::YieldPercent);
    assert_eq!(ust_2y.provenance, ValueProvenance::Official);
    assert_eq!(ust_2y.value, ratio("4.20"));
    assert_eq!(ust_2y.change_rate, Some(ratio("0.05")));

    let ust_10y = view
        .lines
        .iter()
        .find(|line| line.item == OverviewItem::UsTreasury10Y)
        .expect("10y");
    assert_eq!(ust_10y.unit, OverviewUnit::YieldPercent);
    assert_eq!(ust_10y.provenance, ValueProvenance::Official);
    assert_eq!(ust_10y.value, ratio("4.41"));
    assert_eq!(ust_10y.change_rate, Some(ratio("-0.02")));

    let kr_3y = view
        .lines
        .iter()
        .find(|line| line.item == OverviewItem::KrBond3Y)
        .expect("kr3y");
    assert_eq!(kr_3y.unit, OverviewUnit::YieldPercent);
    assert_eq!(kr_3y.provenance, ValueProvenance::Official);
    assert_eq!(kr_3y.value, ratio("2.94"));
    assert_eq!(kr_3y.change_rate, Some(ratio("0.05")));

    let kr_10y = view
        .lines
        .iter()
        .find(|line| line.item == OverviewItem::KrBond10Y)
        .expect("kr10y");
    assert_eq!(kr_10y.value, ratio("3.15"));

    let usd_krw = view
        .lines
        .iter()
        .find(|line| line.item == OverviewItem::UsdKrw)
        .expect("usdkrw");
    assert_eq!(usd_krw.unit, OverviewUnit::KrwPerUsd);
    assert_eq!(usd_krw.value, ratio("1395.5"));
}

#[test]
fn market_overview_omits_treasury_lines_when_not_configured_without_synthesizing_values() {
    let broker = Arc::new(ScriptedBrokerRead::default());
    let market = Arc::new(ScriptedMarketInfo::default());
    script_minimal_broker(&broker, &market);
    let tools = BrokerMarketTools::connected(Arc::<ScriptedBrokerRead>::clone(&broker))
        .with_market(Arc::<ScriptedMarketInfo>::clone(&market))
        .with_macro_series(Arc::new(MissingMacro))
        .with_clock(Arc::new(testkit_ports::SteppedClock::new(now())));

    let view = tauri::async_runtime::block_on(tools.market_overview())
        .expect("overview")
        .expect("view");
    assert!(view.lines.iter().all(|line| !matches_treasury(line.item)));
}

const fn matches_treasury(item: OverviewItem) -> bool {
    match item {
        OverviewItem::UsTreasury2Y | OverviewItem::UsTreasury10Y => true,
        OverviewItem::Kospi
        | OverviewItem::Kosdaq
        | OverviewItem::KrBond3Y
        | OverviewItem::KrBond10Y
        | OverviewItem::UsdKrw
        | OverviewItem::Sp500
        | OverviewItem::Nasdaq100
        | OverviewItem::CrudeOil
        | OverviewItem::Gold
        | OverviewItem::DollarIndex => false,
    }
}
