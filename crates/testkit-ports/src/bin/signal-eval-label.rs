use domain::{
    AdjustmentBasis, AiProbability, AiProbabilityInput, CalendarDate, CalendarYear,
    CalibratedProbability, Calibration, CalibrationKey, CalibrationModel, Candle,
    CandleObservation, CandlePeriod, CandleStatus, CandleTime, CommissionRateFact,
    CommissionValidity, CommonShare, CostEligibleTask, CostRate, Currency, DayNumber,
    DisplayInstrumentName, EstimateContext, EstimateCostPeriod, EstimateOutcome, EstimateTask,
    Horizon, HorizonSelection, HoursPermission, InstrumentId, KoreanMasterDetail,
    LiquidationTrading, ListingStatus, Margin, Market, MarketCalendar, MarketSession, MasterCode,
    MasterInstrument, MasterInstrumentRow, MasterSecurityType, ModelIdentityPart, MonthNumber,
    Nanosecond, NumericInput, NxtTrading, OffsetSeconds, Ohlcv, OutcomeAdjustment, OutcomeFailure,
    OutcomeState, OutcomeUnavailable, Price, PriceAdjustment, Quantity, Ratio, RiskAppetite,
    SessionData, SessionInformation, SignalCondition, SpanSeconds, Symbol, ThresholdKind,
    Thresholds, TimeInterval, TimeSpan, Timestamp, TradeCost, TradeTaxFact, TradingSuspension,
    UnixSeconds, Volatility, estimate_maturity,
};
use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};

const VOLATILITY_BARS: usize = 61;
const CALENDAR_SLACK: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Venue {
    Kr,
    Us,
}
impl Venue {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "KR" => Some(Self::Kr),
            "US" => Some(Self::Us),
            _ => None,
        }
    }
    const fn currency(self) -> Currency {
        match self {
            Self::Kr => Currency::Krw,
            Self::Us => Currency::Usd,
        }
    }
    const fn market(self) -> Market {
        match self {
            Self::Kr => Market::Kr,
            Self::Us => Market::Us,
        }
    }
    const fn basis_offset(self) -> i32 {
        match self {
            Self::Kr => 32_400,
            Self::Us => -18_000,
        }
    }
    fn commission(self) -> Option<Ratio> {
        ratio(match self {
            Self::Kr => "0.00015",
            Self::Us => "0.001",
        })
    }
    fn sell_tax(self) -> Option<Ratio> {
        ratio(match self {
            Self::Kr => "0.002",
            Self::Us => "0.0002",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Span {
    FewDays,
    WeeksToMonths,
}
impl Span {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "5" => Some(Self::FewDays),
            "40" => Some(Self::WeeksToMonths),
            _ => None,
        }
    }
    const fn selection(self) -> HorizonSelection {
        match self {
            Self::FewDays => HorizonSelection::FewDays,
            Self::WeeksToMonths => HorizonSelection::WeeksToMonths,
        }
    }
    const fn days(self) -> usize {
        match self {
            Self::FewDays => 5,
            Self::WeeksToMonths => 40,
        }
    }
    const fn label(self) -> &'static str {
        match self {
            Self::FewDays => "5",
            Self::WeeksToMonths => "40",
        }
    }
}

struct Day {
    date: CalendarDate,
    session: MarketSession,
}

struct Calendar {
    days: Vec<Day>,
    calendars: Vec<MarketCalendar>,
    index: BTreeMap<CalendarDate, usize>,
}
impl Calendar {
    fn build(days: Vec<Day>) -> Option<Self> {
        let mut calendars = Vec::new();
        for ((previous, today), next) in days
            .iter()
            .zip(days.iter().skip(1))
            .zip(days.iter().skip(2))
        {
            calendars.push(
                MarketCalendar::try_new(
                    previous.session.clone(),
                    today.session.clone(),
                    next.session.clone(),
                )
                .ok()?,
            );
        }
        let index = days
            .iter()
            .enumerate()
            .map(|(position, day)| (day.date, position))
            .collect();
        Some(Self {
            days,
            calendars,
            index,
        })
    }
    fn window(&self, date: CalendarDate, span: Span) -> Option<&[MarketCalendar]> {
        let position = *self.index.get(&date)?;
        let first = position.checked_sub(1)?;
        let last = first
            .checked_add(span.days())?
            .checked_add(CALENDAR_SLACK)?
            .min(self.calendars.len());
        self.calendars.get(first..last)
    }
    fn close_of(&self, date: CalendarDate) -> Option<Timestamp> {
        let position = *self.index.get(&date)?;
        let day = self.days.get(position)?;
        day.session
            .sessions()
            .first()
            .map(|segment| segment.session().interval().end())
    }
    fn last_minute_of(&self, date: CalendarDate) -> Option<Timestamp> {
        let close = self.close_of(date)?;
        Timestamp::from_parts(
            UnixSeconds::new(close.utc_seconds().as_i64().checked_sub(60)?),
            Nanosecond::new(0),
            close.offset_seconds(),
        )
        .ok()
    }
}

struct Instrument {
    venue: Venue,
    master: MasterInstrument,
    candles: Vec<Candle>,
    index: BTreeMap<CalendarDate, usize>,
}

struct Query {
    date: CalendarDate,
    span: Span,
    probability: Option<AiProbability>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    UnknownDate,
    History,
    Volatility,
    Task,
    Calendar,
    Cost,
    ExcessiveCost,
    Thresholds,
}
impl Skip {
    const fn label(self) -> &'static str {
        match self {
            Self::UnknownDate => "unknown-date",
            Self::History => "short-history",
            Self::Volatility => "volatility",
            Self::Task => "task",
            Self::Calendar => "calendar",
            Self::Cost => "cost",
            Self::ExcessiveCost => "excessive-cost",
            Self::Thresholds => "thresholds",
        }
    }
}

struct Labeled {
    task: EstimateTask,
    cost: Ratio,
    thresholds: [String; 3],
    decision: &'static str,
    outcome: &'static str,
    resolved: Option<CalendarDate>,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

fn ratio(value: &str) -> Option<Ratio> {
    Ratio::parse(&NumericInput::try_new(value).ok()?).ok()
}

fn date(value: &str) -> Option<CalendarDate> {
    if value.len() != 8 {
        return None;
    }
    CalendarDate::from_parts(
        CalendarYear::new(value.get(..4)?.parse().ok()?),
        MonthNumber::new(value.get(4..6)?.parse().ok()?),
        DayNumber::new(value.get(6..)?.parse().ok()?),
    )
    .ok()
}

fn after(start: Timestamp, seconds: u64) -> Option<Timestamp> {
    start
        .checked_add(TimeSpan::try_new(SpanSeconds::new(seconds), Nanosecond::new(0)).ok()?)
        .ok()
}

fn minutes(value: &str) -> Option<u64> {
    if value.len() != 4 {
        return None;
    }
    let hours: u64 = value.get(..2)?.parse().ok()?;
    let rest: u64 = value.get(2..)?.parse().ok()?;
    hours.checked_mul(3_600)?.checked_add(rest.checked_mul(60)?)
}

fn calendar_day(fields: &[&str]) -> Option<(Venue, Day)> {
    let [venue, day, offset, open, close] = fields else {
        return None;
    };
    let market = Venue::parse(venue)?;
    let date = date(day)?;
    let midnight = date
        .start_at_offset(OffsetSeconds::new(offset.parse().ok()?))
        .ok()?;
    let interval = TimeInterval::try_new(
        after(midnight, minutes(open)?)?,
        after(midnight, minutes(close)?)?,
    )
    .ok()?;
    let regular = Some(SessionData::try_new(interval, None).ok()?);
    let information = match market {
        Venue::Kr => SessionInformation::Kr {
            pre_market: None,
            regular_market: regular,
            after_market: None,
        },
        Venue::Us => SessionInformation::Us {
            day_market: None,
            pre_market: None,
            regular_market: regular,
            after_market: None,
        },
    };
    Some((
        market,
        Day {
            date,
            session: MarketSession::try_new(date, information).ok()?,
        },
    ))
}

fn basis(venue: Venue) -> Option<Timestamp> {
    CalendarDate::from_parts(
        CalendarYear::new(2026),
        MonthNumber::new(12),
        DayNumber::new(1),
    )
    .ok()?
    .start_at_offset(OffsetSeconds::new(venue.basis_offset()))
    .ok()
}

fn master(id: &str, venue: Venue) -> Option<MasterInstrument> {
    let observed_at = basis(venue)?;
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new(match venue {
            Venue::Kr => "KOSPI",
            Venue::Us => "NYSE",
        })
        .ok()?,
        instrument_id: InstrumentId::try_new(id).ok()?,
        symbol: Symbol::try_new(id).ok()?,
        name: DisplayInstrumentName::try_new("eval").ok()?,
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").ok()?),
        currency: venue.currency(),
        listing_status: ListingStatus::Active,
        common_share: CommonShare::Common,
        korean_detail: match venue {
            Venue::Kr => Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            Venue::Us => None,
        },
        observed_at,
    })
    .ok()
}

fn price(value: &str, venue: Venue) -> Option<Price> {
    Price::parse(&NumericInput::try_new(value).ok()?, venue.currency()).ok()
}

fn bar(instrument: &Instrument, fields: &[&str], calendar: &Calendar) -> Option<Candle> {
    let [day, open, high, low, close] = fields else {
        return None;
    };
    let date = date(day)?;
    let position = *calendar.index.get(&date)?;
    let midnight = calendar
        .days
        .get(position)?
        .date
        .start_at_offset(calendar.close_of(date)?.offset_seconds());
    let observed = basis(instrument.venue)?;
    Candle::try_new(
        instrument.master.row().instrument_id.clone(),
        CandleTime::try_new(midnight.ok()?, CandlePeriod::Daily).ok()?,
        PriceAdjustment::Adjusted(AdjustmentBasis::new(observed)),
        Ohlcv::try_new(
            price(open, instrument.venue)?,
            price(high, instrument.venue)?,
            price(low, instrument.venue)?,
            price(close, instrument.venue)?,
            Quantity::parse(&NumericInput::try_new("0").ok()?).ok()?,
        )
        .ok()?,
        CandleObservation::new(observed, CandleStatus::Finalized),
    )
    .ok()
}

fn query(fields: &[&str]) -> Option<Query> {
    let [day, span, probability] = fields else {
        return None;
    };
    Some(Query {
        date: date(day)?,
        span: Span::parse(span)?,
        probability: match *probability {
            "-" => None,
            value => Some(AiProbability::parse(&AiProbabilityInput::try_new(value).ok()?).ok()?),
        },
    })
}

fn calibrated(
    task: &EstimateTask,
    span: Span,
    probability: AiProbability,
) -> Option<CalibratedProbability> {
    let part = |value: &str| ModelIdentityPart::try_new(value).ok();
    let key = CalibrationKey::new(
        CalibrationModel::new(part("eval")?, part("signal")?, part("v1")?),
        Horizon::new(span.selection()),
    );
    Calibration::try_new(key.clone(), &[])
        .ok()?
        .calibrate(&key, probability, task.base_probability())
        .ok()
}

fn outcome_label(outcome: &EstimateOutcome) -> &'static str {
    match outcome.state() {
        OutcomeState::Success => "success",
        OutcomeState::Failure(OutcomeFailure::Stop) => "stop",
        OutcomeState::Failure(OutcomeFailure::Expired) => "expired",
        OutcomeState::Failure(OutcomeFailure::Ambiguous) => "ambiguous",
        OutcomeState::Ongoing => "ongoing",
        OutcomeState::Unavailable(OutcomeUnavailable::MissingCandles) => "missing-candles",
        OutcomeState::Unavailable(
            OutcomeUnavailable::Calendar
            | OutcomeUnavailable::Adjustment
            | OutcomeUnavailable::InvalidCandle
            | OutcomeUnavailable::ConflictingCandles,
        ) => "unavailable",
    }
}

fn estimate_task(
    instrument: &Instrument,
    calendar: &Calendar,
    request: &Query,
    position: usize,
    reference: Price,
) -> Result<EstimateTask, Skip> {
    let first = position
        .checked_add(1)
        .and_then(|end| end.checked_sub(VOLATILITY_BARS))
        .ok_or(Skip::History)?;
    let history = instrument
        .candles
        .get(first..=position)
        .ok_or(Skip::History)?;
    let volatility = Volatility::calculate(history).map_err(|_error| Skip::Volatility)?;
    let observed_at = calendar
        .last_minute_of(request.date)
        .ok_or(Skip::Calendar)?;
    EstimateTask::create(
        EstimateContext::new(
            instrument
                .master
                .price_observation(reference, observed_at)
                .map_err(|_error| Skip::Task)?,
            observed_at,
        ),
        volatility,
        Horizon::new(request.span.selection()),
        HoursPermission::default(),
        RiskAppetite::Neutral,
    )
    .map_err(|_error| Skip::Task)
}

fn cost_rate(value: Option<Ratio>) -> Option<CostRate> {
    CostRate::try_new(value?).ok()
}

fn trade_cost(venue: Venue, task: &EstimateTask, maturity: Timestamp) -> Result<TradeCost, Skip> {
    TradeCost::from_facts(
        Some(CommissionRateFact::from_commissions_result(
            venue.market(),
            cost_rate(venue.commission()).ok_or(Skip::Cost)?,
            CommissionValidity::try_new(None, None).map_err(|_error| Skip::Cost)?,
        )),
        Some(TradeTaxFact::from_schedule_result(
            venue.market(),
            cost_rate(ratio("0")).ok_or(Skip::Cost)?,
            cost_rate(venue.sell_tax()).ok_or(Skip::Cost)?,
        )),
        EstimateCostPeriod::from_calendar_result(task, maturity).map_err(|_error| Skip::Cost)?,
    )
    .map_err(|_error| Skip::Cost)
}

fn judged(
    task: &EstimateTask,
    cost: &TradeCost,
    request: &Query,
) -> Result<([String; 3], &'static str), Skip> {
    let eligible =
        CostEligibleTask::assess(task.clone(), cost).map_err(|_error| Skip::ExcessiveCost)?;
    let fallback = AiProbability::parse(
        &AiProbabilityInput::try_new("50").map_err(|_error| Skip::Thresholds)?,
    )
    .map_err(|_error| Skip::Thresholds)?;
    let used = request.probability.unwrap_or(fallback);
    let calibration = calibrated(task, request.span, used).ok_or(Skip::Thresholds)?;
    let thresholds = Thresholds::create(
        &eligible,
        &calibration,
        Margin::for_appetite(RiskAppetite::Neutral),
    )
    .map_err(|_error| Skip::Thresholds)?;
    let shown = |kind: ThresholdKind| {
        thresholds
            .display(kind)
            .map(|value| value.as_str().to_owned())
            .map_err(|_error| Skip::Thresholds)
    };
    let decision = match request.probability {
        None => "-",
        Some(_) => match (
            thresholds.buy_condition(&calibration),
            thresholds.sell_condition(&calibration),
        ) {
            (Ok(SignalCondition::Met), _) => "buy",
            (_, Ok(SignalCondition::Met)) => "sell-zone",
            (Ok(SignalCondition::Unmet), Ok(SignalCondition::Unmet)) => "hold",
            (Err(_), _) | (_, Err(_)) => return Err(Skip::Thresholds),
        },
    };
    Ok((
        [
            shown(ThresholdKind::Breakeven)?,
            shown(ThresholdKind::Buy)?,
            shown(ThresholdKind::Sell)?,
        ],
        decision,
    ))
}

fn closing_minute(
    instrument: &Instrument,
    calendar: &Calendar,
    request: &Query,
    reference: Price,
) -> Option<Candle> {
    let observed = basis(instrument.venue)?;
    Candle::try_new(
        instrument.master.row().instrument_id.clone(),
        CandleTime::try_new(calendar.close_of(request.date)?, CandlePeriod::Minute).ok()?,
        PriceAdjustment::Adjusted(AdjustmentBasis::new(observed)),
        Ohlcv::try_new(
            reference,
            reference,
            reference,
            reference,
            Quantity::parse(&NumericInput::try_new("0").ok()?).ok()?,
        )
        .ok()?,
        CandleObservation::new(observed, CandleStatus::Finalized),
    )
    .ok()
}

fn resolve(
    instrument: &Instrument,
    calendar: &Calendar,
    task: &EstimateTask,
    request: &Query,
    position: usize,
) -> Result<EstimateOutcome, Skip> {
    let venue = instrument.venue;
    let calendars = calendar
        .window(request.date, request.span)
        .ok_or(Skip::Calendar)?;
    let now = basis(venue).ok_or(Skip::Calendar)?;
    let adjustment = OutcomeAdjustment::from_actions(task, AdjustmentBasis::new(now), &[])
        .map_err(|_error| Skip::Calendar)?;
    let future_end = position
        .checked_add(request.span.days())
        .and_then(|end| end.checked_add(CALENDAR_SLACK))
        .ok_or(Skip::Calendar)?
        .min(instrument.candles.len());
    let mut future = vec![
        closing_minute(instrument, calendar, request, task.reference().price())
            .ok_or(Skip::Calendar)?,
    ];
    future.extend_from_slice(
        instrument
            .candles
            .get(position..future_end)
            .ok_or(Skip::Calendar)?,
    );
    Ok(EstimateOutcome::evaluate(
        task,
        calendars,
        &adjustment,
        &future,
        now,
    ))
}

fn entry_price(instrument: &Instrument, position: usize) -> Option<Price> {
    let next = position
        .checked_add(1)
        .and_then(|after| instrument.candles.get(after));
    match next {
        Some(candle) => Some(candle.values().open()),
        None => Some(instrument.candles.get(position)?.values().close()),
    }
}

fn label(instrument: &Instrument, calendar: &Calendar, request: &Query) -> Result<Labeled, Skip> {
    let position = *instrument
        .index
        .get(&request.date)
        .ok_or(Skip::UnknownDate)?;
    let entry = entry_price(instrument, position).ok_or(Skip::History)?;
    let task = estimate_task(instrument, calendar, request, position, entry)?;
    let calendars = calendar
        .window(request.date, request.span)
        .ok_or(Skip::Calendar)?;
    let maturity = estimate_maturity(&task, calendars).map_err(|_error| Skip::Calendar)?;
    let cost = trade_cost(instrument.venue, &task, maturity)?;
    let (thresholds, decision) = judged(&task, &cost, request)?;
    let outcome = resolve(instrument, calendar, &task, request, position)?;
    Ok(Labeled {
        thresholds,
        cost: cost.rate(),
        decision,
        outcome: outcome_label(&outcome),
        resolved: outcome
            .evidence()
            .filter(|_evidence| outcome.state() != OutcomeState::Ongoing)
            .map(|evidence| evidence.at().offset_calendar_date()),
        task,
    })
}

fn day_text(value: CalendarDate) -> String {
    format!(
        "{:04}{:02}{:02}",
        value.year().as_i32(),
        value.month().as_u8(),
        value.day().as_u8()
    )
}

fn write_label(
    output: &mut impl Write,
    id: &str,
    request: &Query,
    result: Result<Labeled, Skip>,
) -> io::Result<()> {
    let head = format!("{id}\t{}\t{}", day_text(request.date), request.span.label());
    match result {
        Err(skip) => writeln!(
            output,
            "{head}\tskip:{}\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-",
            skip.label()
        ),
        Ok(labeled) => {
            let saved = labeled.task.saved_state();
            let [breakeven, buy, sell] = labeled.thresholds;
            writeln!(
                output,
                "{head}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                labeled.outcome,
                saved.target.as_decimal(),
                saved.stop.as_decimal(),
                saved.base_probability.as_decimal(),
                labeled.cost.as_decimal(),
                breakeven,
                buy,
                sell,
                labeled.decision,
                labeled.resolved.map_or_else(|| String::from("-"), day_text),
                saved.volatility.daily().as_ratio().as_decimal(),
            )
        }
    }
}

struct Session {
    calendars: BTreeMap<Venue, Vec<Day>>,
    built: BTreeMap<Venue, Calendar>,
    current: Option<(String, Instrument)>,
}
impl Session {
    fn calendar(&mut self, venue: Venue) -> io::Result<&Calendar> {
        if !self.built.contains_key(&venue) {
            let days = self
                .calendars
                .remove(&venue)
                .ok_or_else(|| invalid("calendar missing"))?;
            let calendar = Calendar::build(days).ok_or_else(|| invalid("invalid calendar"))?;
            self.built.insert(venue, calendar);
        }
        self.built
            .get(&venue)
            .ok_or_else(|| invalid("calendar missing"))
    }
    fn instrument(&mut self, id: &str, code: &str) -> io::Result<()> {
        let venue = Venue::parse(code).ok_or_else(|| invalid("invalid market"))?;
        self.calendar(venue)?;
        let master = master(id, venue).ok_or_else(|| invalid("invalid instrument"))?;
        self.current = Some((
            id.to_owned(),
            Instrument {
                venue,
                master,
                candles: Vec::new(),
                index: BTreeMap::new(),
            },
        ));
        Ok(())
    }
    fn bar(&mut self, line: &str, rest: &[&str]) -> io::Result<()> {
        let (_, instrument) = self
            .current
            .as_ref()
            .ok_or_else(|| invalid("bar before instrument"))?;
        let calendar = self
            .built
            .get(&instrument.venue)
            .ok_or_else(|| invalid("calendar missing"))?;
        let candle = bar(instrument, rest, calendar).ok_or_else(|| invalid(line))?;
        let date = candle.time().date();
        let (_, current) = self
            .current
            .as_mut()
            .ok_or_else(|| invalid("bar before instrument"))?;
        if current
            .candles
            .last()
            .is_some_and(|last| last.time().date() >= date)
        {
            return Err(invalid("bars out of order"));
        }
        current.index.insert(date, current.candles.len());
        current.candles.push(candle);
        Ok(())
    }
    fn query(&self, line: &str, rest: &[&str], output: &mut impl Write) -> io::Result<()> {
        let request = query(rest).ok_or_else(|| invalid(line))?;
        let (id, instrument) = self
            .current
            .as_ref()
            .ok_or_else(|| invalid("query before instrument"))?;
        let calendar = self
            .built
            .get(&instrument.venue)
            .ok_or_else(|| invalid("calendar missing"))?;
        write_label(output, id, &request, label(instrument, calendar, &request))
    }
    fn line(&mut self, line: &str, output: &mut impl Write) -> io::Result<()> {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.split_first() {
            Some((&"C", rest)) => {
                let (venue, day) =
                    calendar_day(rest).ok_or_else(|| invalid("invalid calendar row"))?;
                self.calendars.entry(venue).or_default().push(day);
                Ok(())
            }
            Some((&"I", [id, code])) => self.instrument(id, code),
            Some((&"B", rest)) => self.bar(line, rest),
            Some((&"Q", rest)) => self.query(line, rest, output),
            Some(_) | None => Err(invalid(line)),
        }
    }
}

fn run(input: impl BufRead, output: &mut impl Write) -> io::Result<()> {
    let mut session = Session {
        calendars: BTreeMap::new(),
        built: BTreeMap::new(),
        current: None,
    };
    for line in input.lines() {
        session.line(&line?, output)?;
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let mut output = io::BufWriter::new(io::stdout().lock());
    run(io::stdin().lock(), &mut output)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::run;

    fn days() -> Vec<String> {
        (1_u32..=31)
            .map(|day| format!("202501{day:02}"))
            .chain((1_u32..=28).map(|day| format!("202502{day:02}")))
            .chain((1_u32..=31).map(|day| format!("202503{day:02}")))
            .collect()
    }

    fn input(future: &[(&str, &str, &str, &str)], query: &str) -> String {
        let calendar = days();
        let mut lines: Vec<String> = calendar
            .iter()
            .map(|day| format!("C\tKR\t{day}\t32400\t0900\t1530"))
            .collect();
        lines.push(String::from("I\t000001\tKR"));
        for (position, day) in calendar.iter().enumerate().take(61) {
            let close = if position % 2 == 0 { "1000" } else { "1020" };
            lines.push(format!("B\t{day}\t{close}\t{close}\t{close}\t{close}"));
        }
        for (day, (open, high, low, close)) in calendar.iter().skip(61).zip(future) {
            lines.push(format!("B\t{day}\t{open}\t{high}\t{low}\t{close}"));
        }
        lines.push(query.to_owned());
        lines.join("\n")
    }

    fn label(future: &[(&str, &str, &str, &str)], query: &str) -> Vec<String> {
        let mut output = Vec::new();
        run(input(future, query).as_bytes(), &mut output).expect("run");
        String::from_utf8(output)
            .expect("utf8")
            .trim_end()
            .split('\t')
            .map(str::to_owned)
            .collect()
    }

    const FLAT: (&str, &str, &str, &str) = ("1000", "1000", "1000", "1000");
    const UP: (&str, &str, &str, &str) = ("1000", "1300", "1000", "1250");
    const DOWN: (&str, &str, &str, &str) = ("1000", "1000", "700", "750");
    const BOTH: (&str, &str, &str, &str) = ("1000", "1300", "700", "1000");

    #[test]
    fn target_first_is_success_and_thresholds_follow_domain() {
        let fields = label(
            &[FLAT, UP, FLAT, FLAT, FLAT, FLAT, FLAT, FLAT, FLAT],
            "Q\t20250302\t5\t-\n",
        );
        assert_eq!(
            fields.get(..4),
            Some(&["000001", "20250302", "5", "success"].map(String::from)[..])
        );
        assert_eq!(fields.get(12).map(String::as_str), Some("20250304"));
        assert_eq!(fields.get(11).map(String::as_str), Some("-"));
        assert!(
            fields
                .get(9)
                .is_some_and(|buy| buy.starts_with('≈') && buy.ends_with('%'))
        );
    }

    #[test]
    fn stop_first_and_same_day_touch_fail() {
        let stop = label(
            &[DOWN, UP, FLAT, FLAT, FLAT, FLAT, FLAT, FLAT, FLAT],
            "Q\t20250302\t5\t-\n",
        );
        assert_eq!(stop.get(3).map(String::as_str), Some("stop"));
        let both = label(
            &[BOTH, FLAT, FLAT, FLAT, FLAT, FLAT, FLAT, FLAT, FLAT],
            "Q\t20250302\t5\t-\n",
        );
        assert_eq!(both.get(3).map(String::as_str), Some("ambiguous"));
        let neither = label(&[FLAT; 9], "Q\t20250302\t5\t-\n");
        assert_eq!(neither.get(3).map(String::as_str), Some("expired"));
    }

    #[test]
    fn overnight_gap_is_not_counted_because_the_entry_is_the_next_open() {
        const GAP: (&str, &str, &str, &str) = ("1100", "1110", "1095", "1100");
        const HELD: (&str, &str, &str, &str) = ("1100", "1100", "1100", "1100");
        let gapped = label(
            &[GAP, HELD, HELD, HELD, HELD, HELD, HELD, HELD, HELD],
            "Q\t20250302\t5\t-\n",
        );
        assert_eq!(gapped.get(3).map(String::as_str), Some("expired"));
        let calm = label(&[FLAT; 9], "Q\t20250302\t5\t-\n");
        assert_eq!(gapped.get(4..11), calm.get(4..11));
    }

    #[test]
    fn future_bars_after_the_signal_do_not_change_the_task() {
        let calm = label(&[FLAT; 9], "Q\t20250302\t5\t-\n");
        let wild = label(&[BOTH; 9], "Q\t20250302\t5\t-\n");
        assert_eq!(calm.get(4..11), wild.get(4..11));
    }

    #[test]
    fn probability_decides_with_domain_thresholds() {
        let high = label(&[FLAT; 9], "Q\t20250302\t5\t90\n");
        assert_eq!(high.get(11).map(String::as_str), Some("buy"));
        let low = label(&[FLAT; 9], "Q\t20250302\t5\t5\n");
        assert_eq!(low.get(11).map(String::as_str), Some("sell-zone"));
        let middle = label(&[FLAT; 9], "Q\t20250302\t5\t30\n");
        assert_eq!(middle.get(11).map(String::as_str), Some("hold"));
    }

    #[test]
    fn short_history_missing_bars_and_bad_rows_are_reported() {
        let early = label(&[FLAT; 9], "Q\t20250120\t5\t-\n");
        assert_eq!(early.get(3).map(String::as_str), Some("skip:short-history"));
        let unknown = label(&[FLAT; 9], "Q\t20250331\t5\t-\n");
        assert_eq!(
            unknown.get(3).map(String::as_str),
            Some("skip:unknown-date")
        );
        let truncated = label(&[FLAT, FLAT], "Q\t20250302\t5\t-\n");
        assert_eq!(
            truncated.get(3).map(String::as_str),
            Some("missing-candles")
        );
        let mut output = Vec::new();
        assert!(run(b"X\t1\n".as_slice(), &mut output).is_err());
        assert!(run(input(&[], "Q\t2025\t5\t-\n").as_bytes(), &mut output).is_err());
    }
}
