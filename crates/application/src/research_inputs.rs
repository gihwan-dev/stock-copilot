use crate::{
    DataAvailability, FinancialStatement, FinancialUnit, Fundamentals, IdentifierError,
    MacroSeries, MacroSeriesId,
};
use domain::{
    Amount, AnnualFinancials, CalendarDate, CalendarYear, Currency, DayNumber,
    FinancialsExtraction, MacroFactorZScores, MacroSeriesShape, MonthNumber, Nanosecond,
    SpanSeconds, Symbol, TimeSpan, Timestamp, UntrustedText,
    extract_annual_financials_or_zero_cash, macro_factor_z_score, monthly_macro_factor_z_score,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroFactorKind {
    LongRate,
    UsdKrw,
    OilPrice,
    Volatility,
}

impl MacroFactorKind {
    pub const ALL: [Self; 4] = [
        Self::LongRate,
        Self::UsdKrw,
        Self::OilPrice,
        Self::Volatility,
    ];

    fn series_id(self) -> Result<MacroSeriesId, IdentifierError> {
        MacroSeriesId::try_new(match self {
            Self::LongRate => "UST_10Y",
            Self::UsdKrw => "DEXKOUS",
            Self::OilPrice => "DCOILWTICO",
            Self::Volatility => "VIXCLS",
        })
    }

    const fn shape(self) -> MacroSeriesShape {
        match self {
            Self::LongRate => MacroSeriesShape::RateLevel,
            Self::UsdKrw | Self::OilPrice | Self::Volatility => MacroSeriesShape::PositivePrice,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroFactorLevel {
    pub kind: MacroFactorKind,
    pub latest: Amount,
    pub as_of: CalendarDate,
    pub z_score: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroFactorReading {
    Ready {
        factors: MacroFactorZScores,
        levels: Vec<MacroFactorLevel>,
    },
    NotConfigured,
    Unavailable,
}

enum FactorRead {
    Ready(MacroFactorLevel),
    NotConfigured,
    Unavailable,
}

async fn read_factor<M: MacroSeries>(
    series: &M,
    kind: MacroFactorKind,
    from: CalendarDate,
    through: CalendarDate,
) -> FactorRead {
    let Ok(id) = kind.series_id() else {
        return FactorRead::Unavailable;
    };
    match series.daily_values(&id, from, through).await {
        Ok(DataAvailability::Available(observations)) => {
            let values: Vec<Amount> = observations
                .iter()
                .map(|item| *item.fact().value().amount())
                .collect();
            let (Some(latest), Some(z_score)) = (
                observations.last(),
                macro_factor_z_score(&values, kind.shape()),
            ) else {
                return FactorRead::Unavailable;
            };
            FactorRead::Ready(MacroFactorLevel {
                kind,
                latest: *latest.fact().value().amount(),
                as_of: latest.fact().as_of(),
                z_score,
            })
        }
        Ok(DataAvailability::NotConfigured) => FactorRead::NotConfigured,
        Ok(DataAvailability::NoData) | Err(_) => FactorRead::Unavailable,
    }
}

fn lookback_start(now: Timestamp) -> Option<CalendarDate> {
    let span = TimeSpan::try_new(SpanSeconds::new(400 * 86_400), Nanosecond::new(0)).ok()?;
    now.checked_sub(span)
        .ok()
        .map(Timestamp::offset_calendar_date)
}

fn monthly_lookback_start(now: Timestamp) -> Option<CalendarDate> {
    let span = TimeSpan::try_new(SpanSeconds::new(1_825 * 86_400), Nanosecond::new(0)).ok()?;
    now.checked_sub(span)
        .ok()
        .map(Timestamp::offset_calendar_date)
}

async fn read_kr_exports<M: MacroSeries>(
    series: &M,
    now: Timestamp,
    through: CalendarDate,
) -> Option<Amount> {
    let from = monthly_lookback_start(now)?;
    let id = MacroSeriesId::try_new("ECOS_403Y001_T").ok()?;
    let Ok(DataAvailability::Available(observations)) =
        series.daily_values(&id, from, through).await
    else {
        return None;
    };
    let values: Vec<Amount> = observations
        .iter()
        .map(|item| *item.fact().value().amount())
        .collect();
    monthly_macro_factor_z_score(&values, MacroSeriesShape::PositivePrice)
}

fn z_of(levels: &[MacroFactorLevel], kind: MacroFactorKind) -> Option<Amount> {
    levels
        .iter()
        .find(|level| level.kind == kind)
        .map(|level| level.z_score)
}

pub async fn read_macro_factors<M: MacroSeries>(series: &M, now: Timestamp) -> MacroFactorReading {
    let through = now.offset_calendar_date();
    let Some(from) = lookback_start(now) else {
        return MacroFactorReading::Unavailable;
    };
    let mut levels = Vec::new();
    let mut missing_key = false;
    let mut failed = false;
    for kind in MacroFactorKind::ALL {
        match read_factor(series, kind, from, through).await {
            FactorRead::Ready(level) => levels.push(level),
            FactorRead::NotConfigured => missing_key = true,
            FactorRead::Unavailable => failed = true,
        }
    }
    if missing_key {
        return MacroFactorReading::NotConfigured;
    }
    let found = (
        z_of(&levels, MacroFactorKind::LongRate),
        z_of(&levels, MacroFactorKind::UsdKrw),
        z_of(&levels, MacroFactorKind::OilPrice),
        z_of(&levels, MacroFactorKind::Volatility),
    );
    match found {
        (Some(long_rate), Some(usd_krw), Some(oil_price), Some(credit_vix)) if !failed => {
            let kr_exports = read_kr_exports(series, now, through).await;
            MacroFactorReading::Ready {
                factors: MacroFactorZScores {
                    long_rate,
                    usd_krw,
                    oil_price,
                    kr_exports,
                    credit_vix,
                },
                levels,
            }
        }
        _ => MacroFactorReading::Unavailable,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnnualFundamentals {
    pub fiscal_year: CalendarYear,
    pub currency: Currency,
    pub latest: AnnualFinancials,
    pub previous: AnnualFinancials,
    pub shares_outstanding: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FundamentalsReading {
    Ready(Box<AnnualFundamentals>),
    NotConfigured,
    NoData,
    Unavailable,
}

#[derive(Clone, Copy)]
enum Shortfall {
    NotConfigured,
    NoData,
    Unavailable,
}

impl Shortfall {
    const fn reading(self) -> FundamentalsReading {
        match self {
            Self::NotConfigured => FundamentalsReading::NotConfigured,
            Self::NoData => FundamentalsReading::NoData,
            Self::Unavailable => FundamentalsReading::Unavailable,
        }
    }
}

enum YearRead {
    Found(Currency, AnnualFinancials),
    NotConfigured,
    NoData,
    Unavailable,
}

fn year_end(year: CalendarYear) -> Option<CalendarDate> {
    CalendarDate::from_parts(year, MonthNumber::new(12), DayNumber::new(31)).ok()
}

fn currency_lines(
    statements: &[FinancialStatement],
    currency: Currency,
) -> Vec<(UntrustedText, Amount)> {
    statements
        .iter()
        .flat_map(FinancialStatement::lines)
        .filter(|line| line.fact().unit() == FinancialUnit::Currency(currency))
        .map(|line| (line.label().clone(), *line.fact().value().amount()))
        .collect()
}

fn extract_for_currency(
    statements: &[FinancialStatement],
    currency: Currency,
) -> FinancialsExtraction {
    let lines = currency_lines(statements, currency);
    if lines.is_empty() {
        return FinancialsExtraction::MissingCoreAccount;
    }
    extract_annual_financials_or_zero_cash(&lines)
}

fn extract_single_currency(
    statements: &[FinancialStatement],
) -> Option<(Currency, AnnualFinancials)> {
    for currency in [Currency::Krw, Currency::Usd] {
        if let FinancialsExtraction::Complete(found) = extract_for_currency(statements, currency) {
            return Some((currency, found));
        }
    }
    None
}

async fn read_year<F: Fundamentals>(
    fundamentals: &F,
    symbol: &Symbol,
    period_end: CalendarDate,
    required_currency: Option<Currency>,
) -> YearRead {
    match fundamentals.statements(symbol, period_end).await {
        Ok(DataAvailability::Available(statements)) => match required_currency {
            Some(currency) => match extract_for_currency(&statements, currency) {
                FinancialsExtraction::Complete(found) => YearRead::Found(currency, found),
                FinancialsExtraction::MissingCoreAccount => YearRead::NoData,
            },
            None => match extract_single_currency(&statements) {
                Some((currency, found)) => YearRead::Found(currency, found),
                None => YearRead::NoData,
            },
        },
        Ok(DataAvailability::NotConfigured) => YearRead::NotConfigured,
        Ok(DataAvailability::NoData) => YearRead::NoData,
        Err(_) => YearRead::Unavailable,
    }
}

fn previous_year(year: CalendarYear) -> CalendarYear {
    CalendarYear::new(year.as_i32().saturating_sub(1))
}

async fn read_pair<F: Fundamentals>(
    fundamentals: &F,
    symbol: &Symbol,
    year: CalendarYear,
) -> Result<(Currency, AnnualFinancials, AnnualFinancials), Shortfall> {
    let earlier = previous_year(year);
    let (Some(latest_end), Some(earlier_end)) = (year_end(year), year_end(earlier)) else {
        return Err(Shortfall::Unavailable);
    };
    let (currency, latest) = match read_year(fundamentals, symbol, latest_end, None).await {
        YearRead::Found(currency, found) => (currency, found),
        YearRead::NotConfigured => return Err(Shortfall::NotConfigured),
        YearRead::NoData => return Err(Shortfall::NoData),
        YearRead::Unavailable => return Err(Shortfall::Unavailable),
    };
    match read_year(fundamentals, symbol, earlier_end, Some(currency)).await {
        YearRead::Found(prev_currency, previous) if prev_currency == currency => {
            Ok((currency, latest, previous))
        }
        YearRead::Found(_, _) | YearRead::NoData => Err(Shortfall::NoData),
        YearRead::NotConfigured => Err(Shortfall::NotConfigured),
        YearRead::Unavailable => Err(Shortfall::Unavailable),
    }
}

pub async fn read_annual_fundamentals<F: Fundamentals>(
    fundamentals: &F,
    symbol: &Symbol,
    now: Timestamp,
) -> FundamentalsReading {
    let last_closed = previous_year(now.offset_calendar_date().year());
    let mut outcome = FundamentalsReading::NoData;
    for year in [last_closed, previous_year(last_closed)] {
        match read_pair(fundamentals, symbol, year).await {
            Ok((currency, latest, previous)) => {
                let Some(period_end) = year_end(year) else {
                    return FundamentalsReading::Unavailable;
                };
                return match fundamentals.share_count(symbol, period_end).await {
                    Ok(DataAvailability::Available(fact))
                        if fact.unit() == FinancialUnit::Count =>
                    {
                        FundamentalsReading::Ready(Box::new(AnnualFundamentals {
                            fiscal_year: year,
                            currency,
                            latest,
                            previous,
                            shares_outstanding: *fact.value().amount(),
                        }))
                    }
                    Ok(DataAvailability::NotConfigured) => FundamentalsReading::NotConfigured,
                    Ok(DataAvailability::Available(_) | DataAvailability::NoData) => {
                        FundamentalsReading::NoData
                    }
                    Err(_) => FundamentalsReading::Unavailable,
                };
            }
            Err(Shortfall::NoData) => outcome = FundamentalsReading::NoData,
            Err(other) => return other.reading(),
        }
    }
    outcome
}
