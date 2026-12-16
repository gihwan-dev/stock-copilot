use std::collections::BTreeMap;
use std::fmt::Display;

use application::ObservedTransaction;
use domain::{
    AssetClass, CalendarDate, Cancellation, Candle, CandleStatus, CommonShare, Currency, Holding,
    Market, MarketCalendar, MarketSession, MarketState, MasterInstrument, Money, Nanosecond,
    OffsetSeconds, ReportedPortfolio, Settlement, SpanSeconds, TimeSpan, Timestamp,
    TransactionKind,
};
use serde_json::{Map, Value, json};

use notion_sink::{code_shape, label_shape};

use crate::account_guard::{Shape, guard_shape};
use crate::records::parse_line;

const KST_SECONDS: i32 = 32_400;
const DAY_SECONDS: i64 = 86_400;
const SETTLEMENT_SLACK_SECONDS: u64 = 86_400;
const DATE_LENGTH: usize = 10;
const ACCOUNT_DIGITS: u32 = 8;
pub(crate) const TRADE_TIME_KEY: &str = "processed_at";
const LEGACY_TRADE_TIME_KEY: &str = "executed_at";
const MASK_MARKS: [char; 5] = ['*', '＊', '●', '•', '○'];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum OutFile {
    CurrentHoldings,
    HoldingSnapshot,
    Account,
    AccountSummary,
    Transaction,
    TransactionCancel,
    DailyPrice,
    Instrument,
    MarketCalendar,
    Disclosure,
    News,
    MacroObservation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteMode {
    Append,
    Replace,
    Upsert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Checked {
    NotionInput,
    LocalOnly,
}

impl OutFile {
    pub(crate) const fn file_name(self) -> &'static str {
        match self {
            Self::CurrentHoldings => "current_holdings.jsonl",
            Self::HoldingSnapshot => "holding_snapshot.jsonl",
            Self::Account => "account.jsonl",
            Self::AccountSummary => "account_summary.jsonl",
            Self::Transaction => "transaction.jsonl",
            Self::TransactionCancel => "transaction_cancelled.jsonl",
            Self::DailyPrice => "daily_price.jsonl",
            Self::Instrument => "instrument.jsonl",
            Self::MarketCalendar => "market_calendar.jsonl",
            Self::Disclosure => "disclosure.jsonl",
            Self::News => "news.jsonl",
            Self::MacroObservation => "macro.jsonl",
        }
    }

    pub(crate) const fn mode(self) -> WriteMode {
        match self {
            Self::CurrentHoldings | Self::Account | Self::Instrument => WriteMode::Replace,
            Self::HoldingSnapshot
            | Self::Transaction
            | Self::TransactionCancel
            | Self::DailyPrice
            | Self::Disclosure
            | Self::News
            | Self::MacroObservation => WriteMode::Append,
            Self::MarketCalendar | Self::AccountSummary => WriteMode::Upsert,
        }
    }

    const fn checked(self) -> Checked {
        match self {
            Self::CurrentHoldings
            | Self::HoldingSnapshot
            | Self::AccountSummary
            | Self::Transaction
            | Self::TransactionCancel
            | Self::DailyPrice
            | Self::Disclosure
            | Self::News => Checked::NotionInput,
            Self::Account | Self::Instrument | Self::MarketCalendar | Self::MacroObservation => {
                Checked::LocalOnly
            }
        }
    }

    pub(crate) const fn kind(self) -> &'static str {
        match self {
            Self::CurrentHoldings => "current_holdings",
            Self::HoldingSnapshot => "holding_snapshot",
            Self::Account => "toss_account",
            Self::AccountSummary => "account_summary",
            Self::Transaction => "transaction",
            Self::TransactionCancel => "transaction_cancel",
            Self::DailyPrice => "daily_price",
            Self::Instrument => "toss_instrument",
            Self::MarketCalendar => "toss_market_calendar",
            Self::Disclosure => "disclosure",
            Self::News => "news",
            Self::MacroObservation => "macro_observation",
        }
    }
}

const HOLDING_FIELDS: [&str; 16] = [
    "kind",
    "account",
    "symbol",
    "market",
    "quantity",
    "average_price",
    "current_price",
    "market_value_krw",
    "cost_krw",
    "pnl_krw",
    "return_rate",
    "weight",
    "sector",
    "concentration",
    "as_of",
    "date",
];
const SUMMARY_FIELDS: [&str; 18] = [
    "kind",
    "date",
    "account",
    "total_market_value_krw",
    "cash_krw",
    "total_assets_krw",
    "unrealized_pnl_krw",
    "realized_pnl_krw",
    "return_rate",
    "max_holding_weight",
    "top3_weight",
    "max_sector_weight",
    "hhi",
    "effective_holdings",
    "concentration",
    "fx_rate",
    "fx_as_of",
    "daily_pnl_krw",
];
const ACCOUNT_FIELDS: [&str; 3] = ["kind", "as_of", "account"];
const ACCOUNT_AMOUNT_PREFIXES: [&str; 5] = [
    "valuation_",
    "purchase_",
    "profit_",
    "daily_profit_",
    "cash_buying_power_",
];
const TRADE_FIELDS: [&str; 14] = [
    "kind",
    "execution_id",
    TRADE_TIME_KEY,
    LEGACY_TRADE_TIME_KEY,
    "account",
    "name",
    "symbol",
    "market",
    "side",
    "quantity",
    "price",
    "amount",
    "fee_tax",
    "currency",
];
const CANCEL_FIELDS: [&str; 3] = ["kind", "account", "execution_id"];
const PRICE_FIELDS: [&str; 10] = [
    "kind", "date", "market", "symbol", "open", "high", "low", "close", "volume", "currency",
];
const INSTRUMENT_FIELDS: [&str; 7] = [
    "kind",
    "market",
    "symbol",
    "listing_market",
    "security_type",
    "currency",
    "share_class",
];
const CALENDAR_FIELDS: [&str; 7] = [
    "kind", "market", "date", "sessions", "state", "start", "end",
];
const DISCLOSURE_FIELDS: [&str; 6] = ["kind", "source", "id", "published_at", "symbol", "url"];
const NEWS_FIELDS: [&str; 5] = ["kind", "source", "id", "published_at", "url"];
const MACRO_FIELDS: [&str; 6] = ["kind", "source", "series", "date", "value", "unit"];

pub(crate) fn field_shape(file: OutFile, fields: &Map<String, Value>, field: &str) -> Shape {
    match listed_shape(file, field) {
        Shape::Free => Shape::Free,
        Shape::Structured => value_shape(fields, field),
    }
}

fn value_shape(fields: &Map<String, Value>, field: &str) -> Shape {
    let text_of = |name: &str| fields.get(name).and_then(Value::as_str);
    let shaped = match field {
        "account" => text_of(field).map(label_shape),
        "name" => text_of(field)
            .zip(text_of("symbol"))
            .map(|(name, symbol)| code_shape(name, symbol)),
        _ => return Shape::Structured,
    };
    shaped.map_or(Shape::Free, guard_shape)
}

fn listed_shape(file: OutFile, field: &str) -> Shape {
    let structured: &[&str] = match file {
        OutFile::CurrentHoldings | OutFile::HoldingSnapshot => &HOLDING_FIELDS,
        OutFile::Account => {
            if ACCOUNT_AMOUNT_PREFIXES
                .iter()
                .any(|prefix| field.starts_with(prefix))
            {
                return Shape::Structured;
            }
            &ACCOUNT_FIELDS
        }
        OutFile::AccountSummary => &SUMMARY_FIELDS,
        OutFile::Transaction => &TRADE_FIELDS,
        OutFile::TransactionCancel => &CANCEL_FIELDS,
        OutFile::DailyPrice => &PRICE_FIELDS,
        OutFile::Instrument => &INSTRUMENT_FIELDS,
        OutFile::MarketCalendar => &CALENDAR_FIELDS,
        OutFile::Disclosure => &DISCLOSURE_FIELDS,
        OutFile::News => &NEWS_FIELDS,
        OutFile::MacroObservation => &MACRO_FIELDS,
    };
    if structured.contains(&field) {
        Shape::Structured
    } else {
        Shape::Free
    }
}

fn text<'value>(value: &'value Value, field: &str) -> Option<&'value str> {
    value.get(field).and_then(Value::as_str)
}

pub(crate) fn trade_time(line: &Value) -> Option<&str> {
    match (
        text(line, TRADE_TIME_KEY),
        text(line, LEGACY_TRADE_TIME_KEY),
    ) {
        (Some(found), None) | (None, Some(found)) => Some(found),
        (Some(_), Some(_)) | (None, None) => None,
    }
}

fn joined(parts: &[Option<&str>]) -> Option<String> {
    parts
        .iter()
        .copied()
        .collect::<Option<Vec<&str>>>()
        .map(|found| found.join("|"))
}

pub(crate) fn key_of(file: OutFile, value: &Value) -> Option<String> {
    if text(value, "kind") != Some(file.kind()) {
        return None;
    }
    match file {
        OutFile::CurrentHoldings | OutFile::Account => joined(&[text(value, "account")]),
        OutFile::AccountSummary => joined(&[text(value, "date"), text(value, "account")]),
        OutFile::HoldingSnapshot => {
            let holding = value.get("holding")?;
            joined(&[
                text(value, "date"),
                text(value, "account"),
                text(holding, "market"),
                text(holding, "symbol"),
            ])
        }
        OutFile::Transaction | OutFile::TransactionCancel => {
            joined(&[text(value, "account"), text(value, "execution_id")])
        }
        OutFile::DailyPrice => joined(&[
            text(value, "date"),
            text(value, "market"),
            text(value, "symbol"),
        ]),
        OutFile::Instrument => joined(&[text(value, "market"), text(value, "symbol")]),
        OutFile::MarketCalendar => joined(&[text(value, "market"), text(value, "date")]),
        OutFile::Disclosure | OutFile::News => joined(&[text(value, "source"), text(value, "id")]),
        OutFile::MacroObservation => joined(&[
            text(value, "source"),
            text(value, "series"),
            text(value, "date"),
        ]),
    }
}

pub(crate) fn cancel_record(trade: &Value) -> Option<Value> {
    Some(json!({
        "kind": OutFile::TransactionCancel.kind(),
        "account": text(trade, "account")?,
        "execution_id": text(trade, "execution_id")?,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Acceptance {
    Accepted,
    Refused,
}

pub(crate) fn accepted(file: OutFile, value: &Value) -> Acceptance {
    match (key_of(file, value), file.checked()) {
        (None, _) => Acceptance::Refused,
        (Some(_), Checked::LocalOnly) => Acceptance::Accepted,
        (Some(_), Checked::NotionInput) => match parse_line(&value.to_string(), 1) {
            Ok(_) => Acceptance::Accepted,
            Err(_) => Acceptance::Refused,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NameRisk {
    Plain,
    AccountLike,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mask {
    Absent,
    Present,
}

pub(crate) fn account_like(value: &str) -> NameRisk {
    let mut run = 0_u32;
    let mut mask = Mask::Absent;
    for letter in value.chars() {
        if letter.is_alphabetic() {
            run = 0;
            mask = Mask::Absent;
            continue;
        }
        if letter.is_numeric() {
            run = run.saturating_add(1);
        }
        if MASK_MARKS.contains(&letter) {
            mask = Mask::Present;
        }
        let masked_digits = match mask {
            Mask::Present => run > 0,
            Mask::Absent => false,
        };
        if run >= ACCOUNT_DIGITS || masked_digits {
            return NameRisk::AccountLike;
        }
    }
    NameRisk::Plain
}

fn safe_name(name: Option<&str>, symbol: &str) -> String {
    name.filter(|value| {
        !value.trim().is_empty()
            && match account_like(value) {
                NameRisk::Plain => true,
                NameRisk::AccountLike => false,
            }
    })
    .unwrap_or(symbol)
    .to_owned()
}

fn plain(text: String) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

fn number(value: impl Display) -> String {
    value.to_string()
}

fn money(value: Money) -> String {
    number(value.amount().as_decimal())
}

pub(crate) const fn kst() -> OffsetSeconds {
    OffsetSeconds::new(KST_SECONDS)
}

pub(crate) fn date_text(date: CalendarDate) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year().as_i32(),
        date.month().as_u8(),
        date.day().as_u8()
    )
}

pub(crate) fn kst_date(at: Timestamp) -> Option<String> {
    at.date_at_offset(kst()).ok().map(date_text)
}

pub(crate) fn kst_instant(at: Timestamp) -> Option<String> {
    let date = kst_date(at)?;
    let local = at
        .utc_seconds()
        .as_i64()
        .checked_add(i64::from(KST_SECONDS))?;
    let of_day = local.checked_rem_euclid(DAY_SECONDS)?;
    let hour = of_day.checked_div(3_600)?;
    let minute = of_day.checked_rem(3_600)?.checked_div(60)?;
    let second = of_day.checked_rem(60)?;
    Some(format!("{date}T{hour:02}:{minute:02}:{second:02}+09:00"))
}

pub(crate) const fn market_text(market: &Market) -> Option<&'static str> {
    match market {
        Market::Kr => Some("KR"),
        Market::Us => Some("US"),
        Market::Unknown(_) => None,
    }
}

pub(crate) const fn currency_text(currency: Currency) -> &'static str {
    match currency {
        Currency::Krw => "KRW",
        Currency::Usd => "USD",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HeldInstrument {
    pub(crate) market: &'static str,
    pub(crate) symbol: String,
    pub(crate) currency: Currency,
    pub(crate) name: String,
}

pub(crate) fn held(holding: &Holding) -> Option<HeldInstrument> {
    let instrument = holding.instrument();
    let symbol = instrument.symbol().as_str();
    Some(HeldInstrument {
        market: market_text(&instrument.market())?,
        symbol: symbol.to_owned(),
        currency: holding.currency(),
        name: safe_name(
            holding
                .reported_name()
                .map(domain::DisplayInstrumentName::as_str),
            symbol,
        ),
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HoldingFigures {
    pub(crate) market_value_krw: Option<String>,
    pub(crate) cost_krw: Option<String>,
    pub(crate) pnl_krw: Option<String>,
    pub(crate) return_rate: Option<String>,
    pub(crate) weight: Option<String>,
    pub(crate) sector: Option<String>,
    pub(crate) concentration: Option<String>,
}

pub(crate) fn holding_line(holding: &Holding, figures: &HoldingFigures) -> Option<Value> {
    let instrument = held(holding)?;
    let current = holding.current_price()?.as_money();
    let mut line = Map::new();
    line.insert("name".to_owned(), Value::from(instrument.name));
    line.insert("symbol".to_owned(), Value::from(instrument.symbol));
    line.insert("market".to_owned(), Value::from(instrument.market));
    line.insert(
        "quantity".to_owned(),
        Value::from(number(holding.quantity().as_decimal())),
    );
    line.insert(
        "average_price".to_owned(),
        Value::from(money(holding.acquisition_price().money())),
    );
    line.insert("current_price".to_owned(), Value::from(money(current)));
    for (field, value) in [
        ("sector", &figures.sector),
        ("market_value_krw", &figures.market_value_krw),
        ("cost_krw", &figures.cost_krw),
        ("pnl_krw", &figures.pnl_krw),
        ("return_rate", &figures.return_rate),
        ("weight", &figures.weight),
        ("concentration", &figures.concentration),
    ] {
        if let Some(found) = value {
            line.insert(field.to_owned(), Value::from(found.as_str()));
        }
    }
    Some(Value::Object(line))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SummaryFigures {
    pub(crate) total_market_value_krw: Option<String>,
    pub(crate) cash_krw: Option<String>,
    pub(crate) total_assets_krw: Option<String>,
    pub(crate) unrealized_pnl_krw: Option<String>,
    pub(crate) return_rate: Option<String>,
    pub(crate) max_holding_weight: Option<String>,
    pub(crate) top3_weight: Option<String>,
    pub(crate) max_sector_weight: Option<String>,
    pub(crate) hhi: Option<String>,
    pub(crate) effective_holdings: Option<String>,
    pub(crate) concentration: Option<String>,
    pub(crate) fx_rate: Option<String>,
    pub(crate) fx_as_of: Option<String>,
    pub(crate) daily_pnl_krw: Option<String>,
}

pub(crate) fn summary_record(date: &str, account: &str, figures: &SummaryFigures) -> Value {
    let mut line = Map::new();
    line.insert(
        "kind".to_owned(),
        Value::from(OutFile::AccountSummary.kind()),
    );
    line.insert("date".to_owned(), Value::from(date));
    line.insert("account".to_owned(), Value::from(account));
    for (field, value) in [
        ("total_market_value_krw", &figures.total_market_value_krw),
        ("cash_krw", &figures.cash_krw),
        ("total_assets_krw", &figures.total_assets_krw),
        ("unrealized_pnl_krw", &figures.unrealized_pnl_krw),
        ("return_rate", &figures.return_rate),
        ("max_holding_weight", &figures.max_holding_weight),
        ("top3_weight", &figures.top3_weight),
        ("max_sector_weight", &figures.max_sector_weight),
        ("hhi", &figures.hhi),
        ("effective_holdings", &figures.effective_holdings),
        ("concentration", &figures.concentration),
        ("fx_rate", &figures.fx_rate),
        ("fx_as_of", &figures.fx_as_of),
        ("daily_pnl_krw", &figures.daily_pnl_krw),
    ] {
        if let Some(found) = value {
            line.insert(field.to_owned(), Value::from(found.as_str()));
        }
    }
    Value::Object(line)
}

pub(crate) fn snapshot_record(date: &str, account: &str, holding: &Value) -> Value {
    json!({
        "kind": OutFile::HoldingSnapshot.kind(),
        "date": date,
        "account": account,
        "holding": holding,
    })
}

pub(crate) fn current_record(as_of: &str, account: &str, holdings: &[Value]) -> Value {
    json!({
        "kind": OutFile::CurrentHoldings.kind(),
        "as_of": as_of,
        "account": account,
        "holdings": holdings,
    })
}

fn put_amounts(
    line: &mut Map<String, Value>,
    prefix: &str,
    amounts: Option<domain::CurrencyAmounts>,
) {
    for currency in [Currency::Krw, Currency::Usd] {
        if let Some(amount) = amounts.and_then(|found| found.amount(currency)) {
            line.insert(
                format!("{prefix}_{}", currency_text(currency).to_ascii_lowercase()),
                Value::from(money(amount)),
            );
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct AccountFacts {
    pub(crate) reported: Option<ReportedPortfolio>,
    pub(crate) cash: BTreeMap<&'static str, Money>,
}

pub(crate) fn account_record(as_of: &str, account: &str, facts: &AccountFacts) -> Value {
    let mut line = Map::new();
    line.insert("kind".to_owned(), Value::from(OutFile::Account.kind()));
    line.insert("as_of".to_owned(), Value::from(as_of));
    line.insert("account".to_owned(), Value::from(account));
    let reported = facts.reported;
    put_amounts(
        &mut line,
        "valuation",
        reported.map(ReportedPortfolio::valuation),
    );
    put_amounts(
        &mut line,
        "purchase",
        reported.map(ReportedPortfolio::purchase),
    );
    put_amounts(&mut line, "profit", reported.map(ReportedPortfolio::profit));
    let daily = reported.and_then(ReportedPortfolio::daily_profit_loss);
    put_amounts(
        &mut line,
        "daily_profit",
        daily.map(domain::PortfolioDailyProfitLoss::amounts),
    );
    if let Some(found) = daily {
        line.insert(
            "daily_profit_rate".to_owned(),
            Value::from(number(found.rate().as_decimal())),
        );
    }
    for (currency, amount) in &facts.cash {
        line.insert(
            format!("cash_buying_power_{currency}"),
            Value::from(money(*amount)),
        );
    }
    Value::Object(line)
}

#[derive(Debug, Default)]
pub(crate) struct Occurrences(BTreeMap<String, u32>);

impl Occurrences {
    fn next(&mut self, base: &str) -> u32 {
        let slot = self.0.entry(base.to_owned()).or_insert(0);
        let current = *slot;
        *slot = current.saturating_add(1);
        current
    }
}

#[derive(Debug)]
struct Trade<'data> {
    side: &'static str,
    market: &'static str,
    symbol: &'data str,
    quantity: String,
    price: String,
    amount: String,
    processed_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TradeKind {
    Trade,
    Other,
}

fn side_of(kind: &TransactionKind) -> Option<&'static str> {
    match kind {
        TransactionKind::Buy => Some("buy"),
        TransactionKind::Sell => Some("sell"),
        TransactionKind::SecuritiesTransferIn
        | TransactionKind::SecuritiesTransferOut
        | TransactionKind::Deposit
        | TransactionKind::Withdrawal
        | TransactionKind::ExchangeIn
        | TransactionKind::ExchangeOut
        | TransactionKind::Dividend
        | TransactionKind::Interest
        | TransactionKind::Fee
        | TransactionKind::Unknown(_) => None,
    }
}

fn trade_kind(data: &domain::TransactionData) -> TradeKind {
    match (side_of(&data.kind), data.settlement, data.cancellation) {
        (Some(_), Settlement::Settled, Cancellation::Regular) => TradeKind::Trade,
        (None, _, _)
        | (Some(_), Settlement::Pending, _)
        | (Some(_), Settlement::Settled, Cancellation::Cancelled) => TradeKind::Other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Security {
    Stock,
    Other,
}

const fn security(data: &domain::TransactionData) -> Security {
    match (&data.asset_class, &data.symbol) {
        (Some(AssetClass::Stock), _) | (None, Some(_)) => Security::Stock,
        (Some(AssetClass::Bond | AssetClass::Option | AssetClass::Unknown(_)), _)
        | (None, None) => Security::Other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Overlap {
    Overlaps,
    Apart,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Guard {
    market: Option<&'static str>,
    symbol: Option<String>,
    side: &'static str,
    first_day: String,
    last_day: String,
}

impl Guard {
    pub(crate) fn overlap(&self, line: &Value) -> Overlap {
        let same = |expected: Option<&str>, field: &str| {
            expected.is_none_or(|wanted| text(line, field) == Some(wanted))
        };
        let within = trade_time(line)
            .and_then(|value| value.get(..DATE_LENGTH))
            .is_some_and(|day| day >= self.first_day.as_str() && day <= self.last_day.as_str());
        if within
            && same(self.market, "market")
            && same(self.symbol.as_deref(), "symbol")
            && same(Some(self.side), "side")
        {
            Overlap::Overlaps
        } else {
            Overlap::Apart
        }
    }
}

fn guard_of(data: &domain::TransactionData) -> Option<Guard> {
    let slack = TimeSpan::try_new(
        SpanSeconds::new(SETTLEMENT_SLACK_SECONDS),
        Nanosecond::new(0),
    )
    .ok()?;
    let settled = data.settlement_date.start_at_offset(kst()).ok()?;
    Some(Guard {
        market: market_text(&data.market),
        symbol: data.symbol.as_ref().map(|found| found.as_str().to_owned()),
        side: side_of(&data.kind)?,
        first_day: kst_date(settled.checked_sub(slack).ok()?)?,
        last_day: kst_date(settled.checked_add(slack).ok()?)?,
    })
}

fn trade(data: &domain::TransactionData) -> Option<Trade<'_>> {
    Some(Trade {
        side: side_of(&data.kind)?,
        market: market_text(&data.market)?,
        symbol: data.symbol.as_ref()?.as_str(),
        quantity: number(data.quantity?.as_decimal()),
        price: money(data.filled_price?.as_money()),
        amount: money(data.amount?),
        processed_at: data.transaction_time?,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TradeRow {
    Row(Value, Option<Guard>),
    Other,
    NonStock,
    Broken(Option<Guard>),
}

pub(crate) fn trade_record(
    account: &str,
    observed: &ObservedTransaction,
    seen: &mut Occurrences,
) -> TradeRow {
    let data = observed.transaction().data();
    match trade_kind(data) {
        TradeKind::Trade => {}
        TradeKind::Other => return TradeRow::Other,
    }
    match security(data) {
        Security::Stock => {}
        Security::Other => return TradeRow::NonStock,
    }
    let guard = guard_of(data);
    match trade_line(account, data, seen) {
        Some(value) => TradeRow::Row(value, guard),
        None => TradeRow::Broken(guard),
    }
}

fn trade_line(
    account: &str,
    data: &domain::TransactionData,
    seen: &mut Occurrences,
) -> Option<Value> {
    let found = trade(data)?;
    let processed_at = kst_instant(found.processed_at)?;
    let fee_tax = data.commission.checked_add(&data.tax).ok()?;
    let base = [
        found.market.to_owned(),
        found.symbol.to_owned(),
        found.side.to_owned(),
        plain(found.quantity.clone()),
        plain(found.price.clone()),
        number(found.processed_at.utc_seconds().as_i64()),
    ]
    .join("|");
    let occurrence = seen.next(&base);
    let identity = broker_toss::sha256_hex(format!("{base}|{occurrence}").as_bytes());
    let mut line = Map::new();
    line.insert("kind".to_owned(), Value::from(OutFile::Transaction.kind()));
    line.insert(
        "execution_id".to_owned(),
        Value::from(format!("toss-{identity}")),
    );
    line.insert(TRADE_TIME_KEY.to_owned(), Value::from(processed_at));
    line.insert("account".to_owned(), Value::from(account));
    line.insert("name".to_owned(), Value::from(found.symbol));
    line.insert("symbol".to_owned(), Value::from(found.symbol));
    line.insert("market".to_owned(), Value::from(found.market));
    line.insert("side".to_owned(), Value::from(found.side));
    line.insert("quantity".to_owned(), Value::from(found.quantity));
    line.insert("price".to_owned(), Value::from(found.price));
    line.insert("amount".to_owned(), Value::from(found.amount));
    line.insert("fee_tax".to_owned(), Value::from(money(fee_tax)));
    line.insert(
        "currency".to_owned(),
        Value::from(currency_text(data.currency)),
    );
    Some(Value::Object(line))
}

pub(crate) fn price_record(instrument: &HeldInstrument, candle: &Candle) -> Option<Value> {
    match candle.status() {
        CandleStatus::Finalized => {}
        CandleStatus::InProgress => return None,
    }
    let values = candle.values();
    Some(json!({
        "kind": OutFile::DailyPrice.kind(),
        "date": date_text(candle.time().date()),
        "market": instrument.market,
        "symbol": instrument.symbol,
        "name": instrument.name,
        "open": money(values.open().as_money()),
        "high": money(values.high().as_money()),
        "low": money(values.low().as_money()),
        "close": money(values.close().as_money()),
        "volume": number(values.volume().as_decimal()),
        "currency": currency_text(instrument.currency),
    }))
}

const fn share_text(share: CommonShare) -> &'static str {
    match share {
        CommonShare::Common => "common",
        CommonShare::Other => "other",
    }
}

pub(crate) fn instrument_key(market: &str, symbol: &str) -> String {
    format!("{market}|{symbol}")
}

pub(crate) fn instrument_record(market: &str, instrument: &MasterInstrument) -> Value {
    let row = instrument.row();
    let symbol = row.symbol.as_str();
    json!({
        "kind": OutFile::Instrument.kind(),
        "market": market,
        "symbol": symbol,
        "listing_market": row.listing_market.as_str(),
        "name": safe_name(Some(row.name.as_str()), symbol),
        "security_type": row.security_type.code().as_str(),
        "currency": currency_text(row.currency),
        "share_class": share_text(row.common_share),
    })
}

const fn state_text(state: MarketState) -> &'static str {
    match state {
        MarketState::Unknown => "unknown",
        MarketState::Closed => "closed",
        MarketState::DayMarket => "day_market",
        MarketState::PreMarket => "pre_market",
        MarketState::RegularMarket => "regular_market",
        MarketState::AfterMarket => "after_market",
    }
}

fn session_record(market: &str, session: &MarketSession) -> Option<Value> {
    let segments = session
        .sessions()
        .iter()
        .map(|segment| {
            let interval = segment.session().interval();
            Some(json!({
                "state": state_text(segment.state()),
                "start": kst_instant(interval.start())?,
                "end": kst_instant(interval.end())?,
            }))
        })
        .collect::<Option<Vec<Value>>>()?;
    Some(json!({
        "kind": OutFile::MarketCalendar.kind(),
        "market": market,
        "date": date_text(session.date()),
        "sessions": segments,
    }))
}

pub(crate) fn calendar_records(market: &str, calendar: &MarketCalendar) -> Vec<Option<Value>> {
    let mut days = vec![
        calendar.previous_business_day().clone(),
        calendar.today().clone(),
        calendar.next_business_day().clone(),
    ];
    days.extend(
        calendar
            .implied_holidays()
            .iter()
            .map(|holiday| holiday.today().clone()),
    );
    days.iter()
        .map(|session| session_record(market, session))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::{OutFile, field_shape};
    use crate::account_guard::Shape;

    fn fields(value: &Value) -> Map<String, Value> {
        value.as_object().cloned().expect("object")
    }

    #[test]
    fn trade_names_and_account_labels_are_structured_only_in_their_own_form() {
        let coded = fields(&json!({"account": "계좌 1", "name": "005930", "symbol": "005930"}));
        assert_eq!(
            field_shape(OutFile::Transaction, &coded, "name"),
            Shape::Structured
        );
        assert_eq!(
            field_shape(OutFile::Transaction, &coded, "account"),
            Shape::Structured
        );
        assert_eq!(
            field_shape(OutFile::Transaction, &coded, "symbol"),
            Shape::Structured
        );
        let written =
            fields(&json!({"account": "끝 37731", "name": "메모 끝 37731", "symbol": "005930"}));
        assert_eq!(
            field_shape(OutFile::Transaction, &written, "name"),
            Shape::Free
        );
        assert_eq!(
            field_shape(OutFile::Transaction, &written, "account"),
            Shape::Free
        );
        assert_eq!(
            field_shape(OutFile::CurrentHoldings, &written, "account"),
            Shape::Free
        );
        assert_eq!(
            field_shape(OutFile::TransactionCancel, &written, "account"),
            Shape::Free
        );
        let other = fields(&json!({"name": "017731", "symbol": "005930"}));
        assert_eq!(
            field_shape(OutFile::Transaction, &other, "name"),
            Shape::Free
        );
        assert_eq!(
            field_shape(OutFile::Transaction, &other, "memo"),
            Shape::Free
        );
    }
}
