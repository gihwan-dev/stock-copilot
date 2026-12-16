use std::cmp::Ordering;
use std::collections::BTreeMap;

use domain::{
    Allocation, AllocationDisplay, AllocationInstrument, AllocationSector, AssetInstrument,
    BuyingPower, Concentration, ConcentrationDisplay, ConcentrationThreshold, ConcentrationWarning,
    Currency, CurrencyAmounts, DisplayDirection, DisplayPrecision, FxRate, Holding, HoldingReturn,
    InstrumentClassification, InstrumentMasterEntry, Money, MoneyChange, NumericInput, Portfolio,
    PortfolioValuation, Ratio, ReportedPortfolio, SectorAssignments, SectorCatalog, Timestamp,
    Total, WeightCaps, display_money, display_percent, display_quotient_percent,
    sector_assignment_from_compositions, unrealized_summary,
};

use crate::toss_records::{HoldingFigures, SummaryFigures, kst_instant};

const WON_PLACES: u8 = 0;
const PERCENT_PLACES: u8 = 2;
const UNIT_PLACES: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RateNeed {
    Needed,
    Unneeded,
}

impl RateNeed {
    pub(crate) const fn with(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unneeded, Self::Unneeded) => Self::Unneeded,
            (Self::Needed, _) | (_, Self::Needed) => Self::Needed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flatness {
    Flat,
    Moved,
}

fn flatness(money: Money) -> Flatness {
    match MoneyChange::new(money).direction() {
        DisplayDirection::Flat => Flatness::Flat,
        DisplayDirection::Up | DisplayDirection::Down => Flatness::Moved,
    }
}

fn foreign_need(amounts: Option<CurrencyAmounts>) -> RateNeed {
    match amounts
        .and_then(|found| found.amount(Currency::Usd))
        .map(flatness)
    {
        Some(Flatness::Moved) => RateNeed::Needed,
        Some(Flatness::Flat) | None => RateNeed::Unneeded,
    }
}

pub(crate) fn rate_need(
    holdings: &[Holding],
    reported: Option<ReportedPortfolio>,
    usd_cash: Option<BuyingPower>,
) -> RateNeed {
    let held = if holdings
        .iter()
        .any(|holding| holding.currency() == Currency::Usd)
    {
        RateNeed::Needed
    } else {
        RateNeed::Unneeded
    };
    let cash = match usd_cash.and_then(|power| power.money().ok()).map(flatness) {
        Some(Flatness::Moved) => RateNeed::Needed,
        Some(Flatness::Flat) | None => RateNeed::Unneeded,
    };
    let daily = reported
        .and_then(ReportedPortfolio::daily_profit_loss)
        .map(domain::PortfolioDailyProfitLoss::amounts);
    [
        cash,
        foreign_need(reported.map(ReportedPortfolio::valuation)),
        foreign_need(reported.map(ReportedPortfolio::purchase)),
        foreign_need(reported.map(ReportedPortfolio::profit)),
        foreign_need(daily),
    ]
    .into_iter()
    .fold(held, RateNeed::with)
}

fn precision(places: u8) -> Option<DisplayPrecision> {
    DisplayPrecision::try_new(places).ok()
}

fn krw_zero() -> Option<Money> {
    Money::parse(&NumericInput::try_new("0").ok()?, Currency::Krw).ok()
}

fn in_krw(money: Money, rate: Option<FxRate>) -> Option<Money> {
    match (money.currency(), flatness(money)) {
        (Currency::Krw, _) => Some(money),
        (Currency::Usd, Flatness::Flat) => krw_zero(),
        (Currency::Usd, Flatness::Moved) => rate?
            .convert_for_aggregation(money)
            .ok()
            .map(|converted| converted.into_parts().0),
    }
}

fn won(money: Money) -> Option<String> {
    match money.currency() {
        Currency::Krw => Some(
            display_money(&money, precision(WON_PLACES)?)
                .digits()
                .as_str()
                .to_owned(),
        ),
        Currency::Usd => None,
    }
}

fn whole_won(money: Money) -> Option<Money> {
    Money::parse(&NumericInput::try_new(&won(money)?).ok()?, Currency::Krw).ok()
}

fn won_in(money: Money, rate: Option<FxRate>) -> Option<String> {
    won(in_krw(money, rate)?)
}

fn row_value(holding: &Holding, rate: Option<FxRate>) -> Option<Money> {
    whole_won(in_krw(holding.evaluate().selected().ok()?, rate)?)
}

fn rows_total(holdings: &[Holding], rate: Option<FxRate>) -> Option<Money> {
    holdings.iter().try_fold(krw_zero()?, |total, holding| {
        total.checked_add(&row_value(holding, rate)?).ok()
    })
}

fn return_percent(rate: HoldingReturn) -> Option<String> {
    match rate {
        HoldingReturn::Defined(quotient) => Some(
            display_quotient_percent(&quotient, precision(PERCENT_PLACES)?)
                .0
                .as_str()
                .to_owned(),
        ),
        HoldingReturn::ZeroCost => None,
    }
}

fn units_percent(display: &AllocationDisplay) -> Option<String> {
    let digits = format!("{:03}", display.units().as_u32());
    let (whole, part) = digits.split_at_checked(digits.len().checked_sub(UNIT_PLACES)?)?;
    Some(format!("{whole}.{part}"))
}

fn fraction_percent(display: &ConcentrationDisplay) -> Option<String> {
    let ratio = Ratio::parse(&NumericInput::try_new(display.as_str()).ok()?).ok()?;
    Some(
        display_percent(&ratio, precision(PERCENT_PLACES)?)
            .as_str()
            .to_owned(),
    )
}

pub(crate) fn sector_assignments(
    entries: &[InstrumentMasterEntry],
    at: Timestamp,
) -> Option<SectorAssignments> {
    let catalog = SectorCatalog::from_response(Vec::new(), at).ok()?;
    let mut unique = BTreeMap::new();
    for entry in entries {
        if let InstrumentMasterEntry::Available(master) = entry
            && let Ok(assignment) = sector_assignment_from_compositions(master, &catalog, &[])
        {
            let _first = unique
                .entry(assignment.instrument().clone())
                .or_insert(assignment);
        }
    }
    SectorAssignments::try_new(unique.into_values().collect()).ok()
}

fn sector_name(sectors: &SectorAssignments, holding: &Holding) -> String {
    match sectors.classification(&AllocationInstrument::new(holding.instrument())) {
        Some(InstrumentClassification::EtfFund) => String::from("ETF"),
        Some(InstrumentClassification::Sector(id)) => id.as_str().to_owned(),
        Some(InstrumentClassification::Unclassified) | None => String::from("미분류"),
    }
}

fn caps_word(weight: &domain::AssetWeight) -> &'static str {
    let caps = WeightCaps::default();
    match (
        weight.cmp_profile_weight(&caps.instrument_cap()),
        weight.cmp_profile_weight(&caps.instrument_warning()),
    ) {
        (Ordering::Greater, _) => "상한 초과",
        (Ordering::Less | Ordering::Equal, Ordering::Greater) => "주의",
        (Ordering::Less | Ordering::Equal, Ordering::Less | Ordering::Equal) => "정상",
    }
}

const UNAVAILABLE: &str = "계산 불가";

fn weight_figures(holding: &Holding, allocation: Option<&Allocation>) -> (Option<String>, String) {
    let key = AssetInstrument::Holding(AllocationInstrument::new(holding.instrument()));
    let entry = allocation
        .and_then(|found| found.assets().instruments().as_ref().ok())
        .and_then(|weights| weights.entries().iter().find(|entry| *entry.key() == key));
    match entry {
        Some(found) => (
            units_percent(found.display()),
            String::from(caps_word(found.weight())),
        ),
        None => (None, String::from(UNAVAILABLE)),
    }
}

pub(crate) fn holding_figures(
    holding: &Holding,
    rate: Option<FxRate>,
    allocation: Option<&Allocation>,
    sectors: &SectorAssignments,
) -> HoldingFigures {
    let valuation = holding.evaluate();
    let (weight, concentration) = weight_figures(holding, allocation);
    HoldingFigures {
        market_value_krw: row_value(holding, rate).and_then(won),
        cost_krw: valuation
            .computed()
            .ok()
            .and_then(|computed| won_in(computed.purchase(), rate)),
        pnl_krw: valuation
            .selected_profit()
            .ok()
            .and_then(|profit| won_in(profit.value(), rate)),
        return_rate: valuation
            .selected_return()
            .ok()
            .and_then(|observed| return_percent(observed.value().rate())),
        weight,
        sector: Some(sector_name(sectors, holding)),
        concentration: Some(concentration),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct AccountInputs {
    pub(crate) holdings: Vec<Holding>,
    pub(crate) reported: Option<ReportedPortfolio>,
    pub(crate) krw: BuyingPower,
    pub(crate) usd: BuyingPower,
}

#[derive(Debug, Clone)]
pub(crate) struct Calculated {
    pub(crate) allocation: Allocation,
    pub(crate) summary: SummaryFigures,
}

fn cash_krw(inputs: &AccountInputs, rate: Option<FxRate>) -> Option<Money> {
    let krw = inputs.krw.money().ok()?;
    let usd = in_krw(inputs.usd.money().ok()?, rate)?;
    krw.checked_add(&usd).ok()
}

fn daily_krw(reported: Option<ReportedPortfolio>, rate: Option<FxRate>) -> Option<Money> {
    let amounts = reported?.daily_profit_loss()?.amounts();
    let krw = amounts.amount(Currency::Krw)?;
    match amounts.amount(Currency::Usd) {
        Some(usd) => krw.checked_add(&in_krw(usd, rate)?).ok(),
        None => Some(krw),
    }
}

const fn warning_word(warning: ConcentrationWarning) -> &'static str {
    match warning {
        ConcentrationWarning::Warning => "쏠림",
        ConcentrationWarning::Clear => "분산",
        ConcentrationWarning::NotApplicable => "보유 없음",
        ConcentrationWarning::Unavailable => UNAVAILABLE,
    }
}

fn max_sector(allocation: &Allocation) -> Option<String> {
    let sectors = allocation.holdings().sectors().as_ref().ok()?;
    let largest = sectors
        .entries()
        .iter()
        .filter(|entry| *entry.key() != AllocationSector::Cash)
        .max_by(|left, right| left.weight().compare(right.weight()))?;
    units_percent(largest.display())
}

fn complete<T>(total: &Total<T>) -> Option<&T> {
    match total {
        Total::Complete(found) => Some(found.value()),
        Total::Incomplete(_) => None,
    }
}

fn valuation_figures(
    inputs: &AccountInputs,
    valuation: &PortfolioValuation,
    rate: Option<FxRate>,
    figures: &mut SummaryFigures,
) {
    let market = complete(valuation.valuation()).and_then(|_| rows_total(&inputs.holdings, rate));
    let cash = cash_krw(inputs, rate).and_then(whole_won);
    let assets = complete(valuation.assets())
        .and(market)
        .zip(cash)
        .and_then(|(held, spare)| held.checked_add(&spare).ok());
    figures.total_market_value_krw = market.and_then(won);
    figures.cash_krw = cash.and_then(won);
    figures.total_assets_krw = assets.and_then(won);
    let unrealized = unrealized_summary(valuation).total().ok();
    figures.unrealized_pnl_krw = unrealized.and_then(|found| won(found.profit()));
    figures.return_rate = unrealized.and_then(|found| return_percent(found.rate()));
}

fn concentration_figures(allocation: &Allocation, figures: &mut SummaryFigures) {
    let concentration = Concentration::new(allocation);
    if let Some(metrics) = concentration.status().metrics() {
        figures.max_holding_weight = fraction_percent(&metrics.top_one().display());
        figures.top3_weight = fraction_percent(&metrics.top_three().display());
        figures.hhi = Some(metrics.hhi().display().as_str().to_owned());
        figures.effective_holdings = Some(metrics.effective_count().display().as_str().to_owned());
    }
    figures.max_sector_weight = max_sector(allocation);
    figures.concentration = Some(String::from(warning_word(
        concentration.warning_with_threshold(&ConcentrationThreshold::default()),
    )));
}

pub(crate) fn calculate(
    inputs: &AccountInputs,
    rate: Option<FxRate>,
    sectors: &SectorAssignments,
) -> Option<Calculated> {
    let mut portfolio = Portfolio::new(inputs.holdings.clone(), inputs.krw, inputs.usd).ok()?;
    if let Some(reported) = inputs.reported {
        portfolio = portfolio.with_reported(reported);
    }
    let valuation = portfolio.evaluate(rate);
    let allocation = Allocation::new(&valuation, sectors);
    let mut summary = SummaryFigures::default();
    valuation_figures(inputs, &valuation, rate, &mut summary);
    concentration_figures(&allocation, &mut summary);
    summary.daily_pnl_krw = daily_krw(inputs.reported, rate).and_then(won);
    if let Some(used) = rate {
        summary.fx_rate = Some(
            used.quote_per_base()
                .as_money()
                .amount()
                .as_decimal()
                .to_string(),
        );
        summary.fx_as_of = kst_instant(used.as_of());
    }
    Some(Calculated {
        allocation,
        summary,
    })
}
