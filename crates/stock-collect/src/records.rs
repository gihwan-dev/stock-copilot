use std::fmt;

use application::{
    AccountSummary, BatchError, CollectBatch, CollectRecord, CurrentHoldings, DailyPrice,
    DecimalText, DisclosureItem, HoldingLine, HoldingSnapshot, MarketCode, NewsItem, RecordText,
    TradeCancel, TradeExecution, TradeSide,
};
use serde::Deserialize;

use crate::validate::{self, FieldError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MarketLine {
    #[serde(rename = "KR")]
    Kr,
    #[serde(rename = "US")]
    Us,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SideLine {
    Buy,
    Sell,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoldingFields {
    pub name: String,
    pub symbol: String,
    pub market: MarketLine,
    pub sector: Option<String>,
    pub quantity: String,
    pub average_price: String,
    pub current_price: String,
    pub market_value_krw: Option<String>,
    pub cost_krw: Option<String>,
    pub pnl_krw: Option<String>,
    pub return_rate: Option<String>,
    pub weight: Option<String>,
    pub concentration: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurrentHoldingsFields {
    pub as_of: String,
    pub account: String,
    pub holdings: Vec<HoldingFields>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotFields {
    pub date: String,
    pub account: String,
    pub holding: HoldingFields,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummaryFields {
    pub date: String,
    pub account: String,
    pub total_market_value_krw: Option<String>,
    pub cash_krw: Option<String>,
    pub total_assets_krw: Option<String>,
    pub unrealized_pnl_krw: Option<String>,
    pub realized_pnl_krw: Option<String>,
    pub return_rate: Option<String>,
    pub max_holding_weight: Option<String>,
    pub top3_weight: Option<String>,
    pub max_sector_weight: Option<String>,
    pub hhi: Option<String>,
    pub effective_holdings: Option<String>,
    pub concentration: Option<String>,
    pub fx_rate: Option<String>,
    pub fx_as_of: Option<String>,
    pub daily_pnl_krw: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradeFields {
    pub execution_id: String,
    #[serde(alias = "executed_at")]
    pub processed_at: String,
    pub account: String,
    pub name: String,
    pub symbol: String,
    pub market: MarketLine,
    pub side: SideLine,
    pub quantity: String,
    pub price: String,
    pub amount: String,
    pub fee_tax: Option<String>,
    pub currency: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelFields {
    pub account: String,
    pub execution_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisclosureFields {
    pub source: String,
    pub id: String,
    pub published_at: String,
    pub company: String,
    pub symbol: Option<String>,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewsFields {
    pub source: String,
    pub id: String,
    pub published_at: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub symbols: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceFields {
    pub date: String,
    pub market: MarketLine,
    pub symbol: String,
    pub name: Option<String>,
    pub open: String,
    pub high: String,
    pub low: String,
    pub close: String,
    pub volume: Option<String>,
    pub currency: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecordLine {
    CurrentHoldings(CurrentHoldingsFields),
    HoldingSnapshot(SnapshotFields),
    AccountSummary(SummaryFields),
    Transaction(TradeFields),
    TransactionCancel(CancelFields),
    Disclosure(DisclosureFields),
    News(NewsFields),
    DailyPrice(PriceFields),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineNumber(usize);

impl fmt::Display for LineNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputError {
    Shape(LineNumber),
    Field(LineNumber, &'static str, FieldError),
    Batch(BatchError),
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape(line) => write!(
                f,
                "입력 {line}번째 줄을 레코드로 읽지 못했습니다(JSON 형식, 알 수 없는 kind·필드, 빠진 필드, 숫자를 문자열로 쓰지 않은 값 등). 입력 전체를 적재하지 않았습니다."
            ),
            Self::Field(line, field, error) => write!(
                f,
                "입력 {line}번째 줄의 {field} 값이 올바르지 않습니다({error}). 입력 전체를 적재하지 않았습니다."
            ),
            Self::Batch(error) => write!(f, "{error} 입력 전체를 적재하지 않았습니다."),
        }
    }
}

type Field<T> = Result<T, (&'static str, FieldError)>;

fn named<T>(name: &'static str, result: Result<T, FieldError>) -> Field<T> {
    result.map_err(|error| (name, error))
}

fn optional<T>(
    name: &'static str,
    value: Option<String>,
    convert: fn(String) -> Result<T, FieldError>,
) -> Field<Option<T>> {
    value
        .map(convert)
        .transpose()
        .map_err(|error| (name, error))
}

fn decimal(name: &'static str, value: String) -> Field<DecimalText> {
    named(name, validate::decimal(value))
}

fn text(name: &'static str, value: String) -> Field<RecordText> {
    named(name, validate::text(value))
}

const fn market(line: MarketLine) -> MarketCode {
    match line {
        MarketLine::Kr => MarketCode::Kr,
        MarketLine::Us => MarketCode::Us,
    }
}

fn holding(fields: HoldingFields) -> Field<HoldingLine> {
    Ok(HoldingLine {
        name: named("name", validate::broker_text(fields.name))?,
        symbol: named("symbol", validate::key_text(fields.symbol))?,
        market: market(fields.market),
        sector: optional("sector", fields.sector, validate::broker_select)?,
        quantity: decimal("quantity", fields.quantity)?,
        average_price: decimal("average_price", fields.average_price)?,
        current_price: decimal("current_price", fields.current_price)?,
        market_value_krw: optional(
            "market_value_krw",
            fields.market_value_krw,
            validate::decimal,
        )?,
        cost_krw: optional("cost_krw", fields.cost_krw, validate::decimal)?,
        pnl_krw: optional("pnl_krw", fields.pnl_krw, validate::decimal)?,
        return_rate: optional("return_rate", fields.return_rate, validate::decimal)?,
        weight: optional("weight", fields.weight, validate::decimal)?,
        concentration: optional(
            "concentration",
            fields.concentration,
            validate::broker_select,
        )?,
    })
}

fn summary(fields: SummaryFields) -> Field<CollectRecord> {
    let number = validate::decimal;
    Ok(CollectRecord::AccountSummary(AccountSummary {
        date: named("date", validate::date(fields.date))?,
        account: named("account", validate::account(fields.account))?,
        total_market_value_krw: optional(
            "total_market_value_krw",
            fields.total_market_value_krw,
            number,
        )?,
        cash_krw: optional("cash_krw", fields.cash_krw, number)?,
        total_assets_krw: optional("total_assets_krw", fields.total_assets_krw, number)?,
        unrealized_pnl_krw: optional("unrealized_pnl_krw", fields.unrealized_pnl_krw, number)?,
        realized_pnl_krw: optional("realized_pnl_krw", fields.realized_pnl_krw, number)?,
        return_rate: optional("return_rate", fields.return_rate, number)?,
        max_holding_weight: optional("max_holding_weight", fields.max_holding_weight, number)?,
        top3_weight: optional("top3_weight", fields.top3_weight, number)?,
        max_sector_weight: optional("max_sector_weight", fields.max_sector_weight, number)?,
        hhi: optional("hhi", fields.hhi, number)?,
        effective_holdings: optional("effective_holdings", fields.effective_holdings, number)?,
        concentration: optional(
            "concentration",
            fields.concentration,
            validate::broker_select,
        )?,
        fx_rate: optional("fx_rate", fields.fx_rate, number)?,
        fx_as_of: optional("fx_as_of", fields.fx_as_of, validate::instant)?,
        daily_pnl_krw: optional("daily_pnl_krw", fields.daily_pnl_krw, number)?,
    }))
}

fn trade(fields: TradeFields) -> Field<CollectRecord> {
    Ok(CollectRecord::Transaction(TradeExecution {
        execution_id: named("execution_id", validate::key_text(fields.execution_id))?,
        processed_at: named("processed_at", validate::instant(fields.processed_at))?,
        account: named("account", validate::account(fields.account))?,
        name: named("name", validate::broker_text(fields.name))?,
        symbol: named("symbol", validate::key_text(fields.symbol))?,
        market: market(fields.market),
        side: match fields.side {
            SideLine::Buy => TradeSide::Buy,
            SideLine::Sell => TradeSide::Sell,
        },
        quantity: decimal("quantity", fields.quantity)?,
        price: decimal("price", fields.price)?,
        amount: decimal("amount", fields.amount)?,
        fee_tax: optional("fee_tax", fields.fee_tax, validate::decimal)?,
        currency: optional("currency", fields.currency, validate::broker_select)?,
    }))
}

fn cancel(fields: CancelFields) -> Field<CollectRecord> {
    Ok(CollectRecord::TransactionCancel(TradeCancel {
        account: named("account", validate::account(fields.account))?,
        execution_id: named("execution_id", validate::key_text(fields.execution_id))?,
    }))
}

fn price(fields: PriceFields) -> Field<CollectRecord> {
    Ok(CollectRecord::DailyPrice(DailyPrice {
        date: named("date", validate::date(fields.date))?,
        market: market(fields.market),
        symbol: named("symbol", validate::key_text(fields.symbol))?,
        name: optional("name", fields.name, validate::text)?,
        open: decimal("open", fields.open)?,
        high: decimal("high", fields.high)?,
        low: decimal("low", fields.low)?,
        close: decimal("close", fields.close)?,
        volume: optional("volume", fields.volume, validate::decimal)?,
        currency: optional("currency", fields.currency, validate::broker_select)?,
    }))
}

fn current_holdings(fields: CurrentHoldingsFields) -> Field<CollectRecord> {
    Ok(CollectRecord::CurrentHoldings(CurrentHoldings {
        as_of: named("as_of", validate::instant(fields.as_of))?,
        account: named("account", validate::account(fields.account))?,
        holdings: fields
            .holdings
            .into_iter()
            .map(holding)
            .collect::<Field<Vec<HoldingLine>>>()?,
    }))
}

fn snapshot(fields: SnapshotFields) -> Field<CollectRecord> {
    Ok(CollectRecord::HoldingSnapshot(HoldingSnapshot {
        date: named("date", validate::date(fields.date))?,
        account: named("account", validate::account(fields.account))?,
        holding: holding(fields.holding)?,
    }))
}

fn disclosure(fields: DisclosureFields) -> Field<CollectRecord> {
    Ok(CollectRecord::Disclosure(DisclosureItem {
        source: named("source", validate::key_select_text(fields.source))?,
        id: named("id", validate::key_text(fields.id))?,
        published_at: named("published_at", validate::instant(fields.published_at))?,
        company: text("company", fields.company)?,
        symbol: optional("symbol", fields.symbol, validate::text)?,
        title: text("title", fields.title)?,
        url: named("url", validate::url(fields.url))?,
    }))
}

fn news(fields: NewsFields) -> Field<CollectRecord> {
    Ok(CollectRecord::News(NewsItem {
        source: named("source", validate::key_select_text(fields.source))?,
        id: named("id", validate::key_text(fields.id))?,
        published_at: named("published_at", validate::instant(fields.published_at))?,
        title: text("title", fields.title)?,
        url: named("url", validate::url(fields.url))?,
        symbols: fields
            .symbols
            .into_iter()
            .map(|symbol| text("symbols", symbol))
            .collect::<Field<Vec<RecordText>>>()?,
    }))
}

fn convert(line: RecordLine) -> Field<CollectRecord> {
    match line {
        RecordLine::CurrentHoldings(fields) => current_holdings(fields),
        RecordLine::HoldingSnapshot(fields) => snapshot(fields),
        RecordLine::AccountSummary(fields) => summary(fields),
        RecordLine::Transaction(fields) => trade(fields),
        RecordLine::TransactionCancel(fields) => cancel(fields),
        RecordLine::Disclosure(fields) => disclosure(fields),
        RecordLine::News(fields) => news(fields),
        RecordLine::DailyPrice(fields) => price(fields),
    }
}

pub fn parse_line(text: &str, number: usize) -> Result<CollectRecord, InputError> {
    let line = LineNumber(number);
    let parsed: RecordLine =
        serde_json::from_str(text).map_err(|_error| InputError::Shape(line))?;
    convert(parsed).map_err(|(field, error)| InputError::Field(line, field, error))
}

pub fn parse_jsonl(input: &str) -> Result<CollectBatch, InputError> {
    let mut records = Vec::new();
    for (index, text) in input.lines().enumerate() {
        if text.trim().is_empty() {
            continue;
        }
        records.push(parse_line(text, index.saturating_add(1))?);
    }
    CollectBatch::try_new(records).map_err(InputError::Batch)
}
