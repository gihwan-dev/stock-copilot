use crate::{
    CollectedCount, DataAvailability, DiagnosticEvent, DiagnosticText, DiagnosticsSink,
    FinancialSource, FinancialStatement, FinancialUnit, Fundamentals, IdentifierError,
    InformationError, MacroSeries, MacroSeriesId, ParseDropDiagnosis, ParseDropReason,
    ParseDropSource, ParseDropStage,
};
use domain::{
    Amount, AnnualFinancials, CalendarDate, CalendarYear, Currency, DataSource, DayNumber,
    FinancialsExtraction, MacroFactorZScores, MacroSeriesShape, MonthNumber, Nanosecond,
    SpanSeconds, StatementLayout, Symbol, TimeSpan, Timestamp, UntrustedText,
    extract_annual_financials_for_layout, extract_treasury_stock_abs, macro_factor_z_score,
    monthly_macro_factor_z_score, scoring_statement_layout, statement_layout,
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

const fn data_source_for_macro(kind: MacroFactorKind) -> DataSource {
    match kind {
        MacroFactorKind::LongRate => DataSource::UsTreasury,
        MacroFactorKind::UsdKrw | MacroFactorKind::OilPrice | MacroFactorKind::Volatility => {
            DataSource::Fred
        }
    }
}

fn emit_research_drop(diagnostics: Option<&dyn DiagnosticsSink>, diagnosis: ParseDropDiagnosis) {
    if let Some(sink) = diagnostics {
        sink.record(&DiagnosticEvent::ParseDrop(diagnosis));
    }
}

fn research_drop(
    source: DataSource,
    reason: ParseDropReason,
    dropped: CollectedCount,
    detail: DiagnosticText,
) -> ParseDropDiagnosis {
    ParseDropDiagnosis {
        source: ParseDropSource::from_data_source(source),
        stage: ParseDropStage::ResearchInputs,
        reason,
        dropped,
        kept: CollectedCount::new(0_u32),
        detail,
    }
}

async fn read_factor<M: MacroSeries>(
    series: &M,
    kind: MacroFactorKind,
    from: CalendarDate,
    through: CalendarDate,
    diagnostics: Option<&dyn DiagnosticsSink>,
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
                if !observations.is_empty() {
                    let count = observations
                        .iter()
                        .fold(0_u32, |acc, _| acc.saturating_add(1_u32));
                    emit_research_drop(
                        diagnostics,
                        research_drop(
                            data_source_for_macro(kind),
                            ParseDropReason::MissingRequiredField,
                            CollectedCount::new(count),
                            DiagnosticText::new("macro-series-insufficient-for-zscore"),
                        ),
                    );
                }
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
    read_macro_factors_with_diagnostics(series, now, None).await
}

pub async fn read_macro_factors_with_diagnostics<M: MacroSeries>(
    series: &M,
    now: Timestamp,
    diagnostics: Option<&dyn DiagnosticsSink>,
) -> MacroFactorReading {
    let through = now.offset_calendar_date();
    let Some(from) = lookback_start(now) else {
        return MacroFactorReading::Unavailable;
    };
    let mut levels = Vec::new();
    let mut missing_key = false;
    let mut failed = false;
    for kind in MacroFactorKind::ALL {
        match read_factor(series, kind, from, through, diagnostics).await {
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
    pub treasury_stock_abs: Option<Amount>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FundamentalsReading {
    Ready(Box<AnnualFundamentals>),
    NotConfigured,
    NoData,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FundamentalsGap {
    NoStatements,
    CurrencyMismatch,
    CoreAccountsMissing(StatementLayout),
    NoShareCount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FundamentalsOutage {
    Transient,
    Persistent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplainedFundamentals {
    Ready(Box<AnnualFundamentals>, StatementLayout),
    NotConfigured,
    Missing(FundamentalsGap),
    Unavailable(FundamentalsOutage),
}

impl ExplainedFundamentals {
    #[must_use]
    pub fn reading(self) -> FundamentalsReading {
        match self {
            Self::Ready(found, _layout) => FundamentalsReading::Ready(found),
            Self::NotConfigured => FundamentalsReading::NotConfigured,
            Self::Missing(_gap) => FundamentalsReading::NoData,
            Self::Unavailable(_outage) => FundamentalsReading::Unavailable,
        }
    }
}

const fn outage_of(error: &InformationError) -> FundamentalsOutage {
    match error {
        InformationError::Unavailable(_reset) => FundamentalsOutage::Transient,
        InformationError::InvalidResponse(_) | InformationError::InvalidCredential(_) => {
            FundamentalsOutage::Persistent
        }
    }
}

const fn more_telling(kept: FundamentalsGap, found: FundamentalsGap) -> FundamentalsGap {
    match kept {
        FundamentalsGap::NoStatements => found,
        FundamentalsGap::CurrencyMismatch
        | FundamentalsGap::CoreAccountsMissing(_)
        | FundamentalsGap::NoShareCount => kept,
    }
}

#[derive(Clone, Copy)]
enum Shortfall {
    NotConfigured,
    Missing(FundamentalsGap),
    Unavailable(FundamentalsOutage),
}

impl Shortfall {
    const fn explained(self) -> ExplainedFundamentals {
        match self {
            Self::NotConfigured => ExplainedFundamentals::NotConfigured,
            Self::Missing(gap) => ExplainedFundamentals::Missing(gap),
            Self::Unavailable(outage) => ExplainedFundamentals::Unavailable(outage),
        }
    }
}

enum YearRead {
    Found(Currency, AnnualFinancials, Option<Amount>, StatementLayout),
    NotConfigured,
    Missing(FundamentalsGap),
    Unavailable(FundamentalsOutage),
}

fn statement_data_source(statements: &[FinancialStatement]) -> DataSource {
    for statement in statements {
        if let Some(line) = statement.lines().first() {
            return match line.fact().source() {
                FinancialSource::Dart => DataSource::DartFundamentals,
                FinancialSource::SecEdgar => DataSource::SecEdgar,
            };
        }
    }
    DataSource::DartFundamentals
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

fn layout_of(statements: &[FinancialStatement]) -> StatementLayout {
    let lines: Vec<(UntrustedText, Amount)> = statements
        .iter()
        .flat_map(FinancialStatement::lines)
        .filter(|line| match line.fact().unit() {
            FinancialUnit::Currency(_) => true,
            FinancialUnit::Percent | FinancialUnit::Multiple | FinancialUnit::Count => false,
        })
        .map(|line| (line.label().clone(), *line.fact().value().amount()))
        .collect();
    match (statement_layout(&lines), scoring_statement_layout(&lines)) {
        (StatementLayout::General, StatementLayout::General) => StatementLayout::General,
        (StatementLayout::Financial, _) | (_, StatementLayout::Financial) => {
            StatementLayout::Financial
        }
    }
}

fn missing_layout(statements: &[FinancialStatement], tried: StatementLayout) -> StatementLayout {
    match tried {
        StatementLayout::Financial => StatementLayout::Financial,
        StatementLayout::General => layout_of(statements),
    }
}

#[derive(Clone, Copy)]
struct YearRequirement {
    currency: Currency,
    layout: StatementLayout,
}

struct CurrencyExtraction {
    extraction: FinancialsExtraction,
    treasury: Option<Amount>,
    layout: StatementLayout,
}

fn extract_for_currency(
    statements: &[FinancialStatement],
    currency: Currency,
    required_layout: Option<StatementLayout>,
) -> CurrencyExtraction {
    let lines = currency_lines(statements, currency);
    let layout = required_layout.unwrap_or_else(|| scoring_statement_layout(&lines));
    if lines.is_empty() {
        return CurrencyExtraction {
            extraction: FinancialsExtraction::MissingCoreAccount,
            treasury: None,
            layout,
        };
    }
    CurrencyExtraction {
        extraction: extract_annual_financials_for_layout(&lines, layout),
        treasury: extract_treasury_stock_abs(&lines),
        layout,
    }
}

fn extract_single_currency(statements: &[FinancialStatement]) -> Option<YearRead> {
    for currency in [Currency::Krw, Currency::Usd] {
        let read = extract_for_currency(statements, currency, None);
        if let FinancialsExtraction::Complete(found) = read.extraction {
            return Some(YearRead::Found(currency, found, read.treasury, read.layout));
        }
    }
    None
}

fn extract_year_from_statements(
    statements: &[FinancialStatement],
    requirement: Option<YearRequirement>,
    diagnostics: Option<&dyn DiagnosticsSink>,
) -> YearRead {
    let has_lines = statements
        .iter()
        .any(|statement| !statement.lines().is_empty());
    let source = statement_data_source(statements);
    if let Some(YearRequirement { currency, layout }) = requirement {
        let read = extract_for_currency(statements, currency, Some(layout));
        if let FinancialsExtraction::Complete(found) = read.extraction {
            return YearRead::Found(currency, found, read.treasury, read.layout);
        }
        if has_lines {
            let mismatch = currency_lines(statements, currency).is_empty();
            let (reason, gap) = if mismatch {
                (
                    ParseDropReason::CurrencyOrPeriodMismatch,
                    FundamentalsGap::CurrencyMismatch,
                )
            } else {
                (
                    ParseDropReason::UnmappedAccountLabel,
                    FundamentalsGap::CoreAccountsMissing(missing_layout(statements, layout)),
                )
            };
            emit_research_drop(
                diagnostics,
                research_drop(
                    source,
                    reason,
                    CollectedCount::new(1_u32),
                    DiagnosticText::new("annual-statements-unusable"),
                ),
            );
            return YearRead::Missing(gap);
        }
        return YearRead::Missing(FundamentalsGap::NoStatements);
    }
    if let Some(found) = extract_single_currency(statements) {
        return found;
    }
    if has_lines {
        emit_research_drop(
            diagnostics,
            research_drop(
                source,
                ParseDropReason::UnmappedAccountLabel,
                CollectedCount::new(1_u32),
                DiagnosticText::new("annual-statements-missing-core-accounts"),
            ),
        );
        return YearRead::Missing(FundamentalsGap::CoreAccountsMissing(layout_of(statements)));
    }
    YearRead::Missing(FundamentalsGap::NoStatements)
}

async fn read_year<F: Fundamentals>(
    fundamentals: &F,
    symbol: &Symbol,
    period_end: CalendarDate,
    requirement: Option<YearRequirement>,
    diagnostics: Option<&dyn DiagnosticsSink>,
) -> YearRead {
    match fundamentals.statements(symbol, period_end).await {
        Ok(DataAvailability::Available(statements)) => {
            extract_year_from_statements(&statements, requirement, diagnostics)
        }
        Ok(DataAvailability::NotConfigured) => YearRead::NotConfigured,
        Ok(DataAvailability::NoData) => YearRead::Missing(FundamentalsGap::NoStatements),
        Err(error) => YearRead::Unavailable(outage_of(&error)),
    }
}

fn previous_year(year: CalendarYear) -> CalendarYear {
    CalendarYear::new(year.as_i32().saturating_sub(1))
}

struct YearPair {
    currency: Currency,
    latest: AnnualFinancials,
    previous: AnnualFinancials,
    treasury: Option<Amount>,
    layout: StatementLayout,
}

async fn read_pair<F: Fundamentals>(
    fundamentals: &F,
    symbol: &Symbol,
    year: CalendarYear,
    diagnostics: Option<&dyn DiagnosticsSink>,
) -> Result<YearPair, Shortfall> {
    let earlier = previous_year(year);
    let (Some(latest_end), Some(earlier_end)) = (year_end(year), year_end(earlier)) else {
        return Err(Shortfall::Unavailable(FundamentalsOutage::Persistent));
    };
    let (currency, latest, treasury, layout) =
        match read_year(fundamentals, symbol, latest_end, None, diagnostics).await {
            YearRead::Found(currency, found, treasury, layout) => {
                (currency, found, treasury, layout)
            }
            YearRead::NotConfigured => return Err(Shortfall::NotConfigured),
            YearRead::Missing(gap) => return Err(Shortfall::Missing(gap)),
            YearRead::Unavailable(outage) => return Err(Shortfall::Unavailable(outage)),
        };
    match read_year(
        fundamentals,
        symbol,
        earlier_end,
        Some(YearRequirement { currency, layout }),
        diagnostics,
    )
    .await
    {
        YearRead::Found(_, previous, _, _) => Ok(YearPair {
            currency,
            latest,
            previous,
            treasury,
            layout,
        }),
        YearRead::Missing(gap) => Err(Shortfall::Missing(gap)),
        YearRead::NotConfigured => Err(Shortfall::NotConfigured),
        YearRead::Unavailable(outage) => Err(Shortfall::Unavailable(outage)),
    }
}

pub async fn read_annual_fundamentals<F: Fundamentals>(
    fundamentals: &F,
    symbol: &Symbol,
    now: Timestamp,
) -> FundamentalsReading {
    read_annual_fundamentals_with_diagnostics(fundamentals, symbol, now, None).await
}

pub async fn read_annual_fundamentals_with_diagnostics<F: Fundamentals>(
    fundamentals: &F,
    symbol: &Symbol,
    now: Timestamp,
    diagnostics: Option<&dyn DiagnosticsSink>,
) -> FundamentalsReading {
    read_annual_fundamentals_explained(fundamentals, symbol, now, diagnostics)
        .await
        .reading()
}

pub async fn read_annual_fundamentals_explained<F: Fundamentals>(
    fundamentals: &F,
    symbol: &Symbol,
    now: Timestamp,
    diagnostics: Option<&dyn DiagnosticsSink>,
) -> ExplainedFundamentals {
    let last_closed = previous_year(now.offset_calendar_date().year());
    let mut kept = FundamentalsGap::NoStatements;
    for year in [last_closed, previous_year(last_closed)] {
        match read_pair(fundamentals, symbol, year, diagnostics).await {
            Ok(pair) => {
                let Some(period_end) = year_end(year) else {
                    return ExplainedFundamentals::Unavailable(FundamentalsOutage::Persistent);
                };
                return match fundamentals.share_count(symbol, period_end).await {
                    Ok(DataAvailability::Available(fact))
                        if fact.unit() == FinancialUnit::Count =>
                    {
                        ExplainedFundamentals::Ready(
                            Box::new(AnnualFundamentals {
                                fiscal_year: year,
                                currency: pair.currency,
                                latest: pair.latest,
                                previous: pair.previous,
                                shares_outstanding: *fact.value().amount(),
                                treasury_stock_abs: pair.treasury,
                            }),
                            pair.layout,
                        )
                    }
                    Ok(DataAvailability::NotConfigured) => ExplainedFundamentals::NotConfigured,
                    Ok(DataAvailability::Available(fact)) => {
                        let source = match fact.source() {
                            FinancialSource::Dart => DataSource::DartFundamentals,
                            FinancialSource::SecEdgar => DataSource::SecEdgar,
                        };
                        emit_research_drop(
                            diagnostics,
                            research_drop(
                                source,
                                ParseDropReason::CurrencyOrPeriodMismatch,
                                CollectedCount::new(1_u32),
                                DiagnosticText::new("share-count-unit-not-count"),
                            ),
                        );
                        ExplainedFundamentals::Missing(FundamentalsGap::NoShareCount)
                    }
                    Ok(DataAvailability::NoData) => {
                        ExplainedFundamentals::Missing(FundamentalsGap::NoShareCount)
                    }
                    Err(error) => ExplainedFundamentals::Unavailable(outage_of(&error)),
                };
            }
            Err(Shortfall::Missing(gap)) => kept = more_telling(kept, gap),
            Err(other) => return other.explained(),
        }
    }
    ExplainedFundamentals::Missing(kept)
}
