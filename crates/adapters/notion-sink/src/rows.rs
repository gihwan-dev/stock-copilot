use application::{
    AccountLabel, AccountSummary, BrokerText, DailyPrice, DisclosureItem, HoldingLine, NewsItem,
    RecordText, TradeExecution,
};
use serde_json::Value;

use crate::properties::{
    Properties, PropertyError, date, empty_date, key_part, number, rich_text, select, title, url,
};
use crate::schema::{
    ACCOUNT_PROPERTY, CASH_PROPERTY, KEY_PROPERTY, MAX_HOLDING_PROPERTY, MAX_SECTOR_PROPERTY,
    TOP3_PROPERTY, TRADE_TIME_PROPERTY, WEIGHT_PROPERTY,
};

#[derive(Debug)]
pub(crate) struct Row {
    pub(crate) key: String,
    pub(crate) properties: Value,
}

fn optional(text: Option<&RecordText>) -> Option<&str> {
    text.map(RecordText::as_str)
}

fn broker(text: Option<&BrokerText>) -> Option<&str> {
    text.map(BrokerText::as_str)
}

fn finish(key: String, mut properties: Properties) -> Result<Row, PropertyError> {
    properties.set(KEY_PROPERTY, title(&key)?);
    Ok(Row {
        key,
        properties: properties.into_value(),
    })
}

fn joined_key(parts: &[&str]) -> Result<String, PropertyError> {
    let checked = parts
        .iter()
        .map(|part| key_part(part))
        .collect::<Result<Vec<&str>, PropertyError>>()?;
    Ok(checked.join("|"))
}

pub(crate) fn holding_key(
    account: &AccountLabel,
    line: &HoldingLine,
) -> Result<String, PropertyError> {
    joined_key(&[
        account.as_str(),
        &line.market.to_string(),
        line.symbol.as_str(),
    ])
}

fn holding_properties(
    account: &AccountLabel,
    line: &HoldingLine,
) -> Result<Properties, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set(ACCOUNT_PROPERTY, select(Some(account.as_str()))?)
        .set("종목명", rich_text(Some(line.name.as_str()))?)
        .set("종목코드", rich_text(Some(line.symbol.as_str()))?)
        .set("시장", select(Some(&line.market.to_string()))?)
        .set(
            "섹터",
            select(Some(broker(line.sector.as_ref()).unwrap_or("미분류")))?,
        )
        .set("수량", number(Some(&line.quantity))?)
        .set("평균 매입가", number(Some(&line.average_price))?)
        .set("현재가", number(Some(&line.current_price))?)
        .set("평가금액(원)", number(line.market_value_krw.as_ref())?)
        .set("매입금액(원)", number(line.cost_krw.as_ref())?)
        .set("원화 손익", number(line.pnl_krw.as_ref())?)
        .set("손익률(%)", number(line.return_rate.as_ref())?)
        .set(WEIGHT_PROPERTY, number(line.weight.as_ref())?)
        .set("종목", select(Some(instrument_choice(line)))?)
        .set("쏠림", select(broker(line.concentration.as_ref()))?);
    Ok(properties)
}

fn instrument_choice(line: &HoldingLine) -> &str {
    let name = line.name.as_str();
    match select(Some(name)) {
        Ok(_) => name,
        Err(_) => line.symbol.as_str(),
    }
}

pub(crate) fn current_holding_row(
    account: &AccountLabel,
    as_of: &str,
    line: &HoldingLine,
) -> Result<Row, PropertyError> {
    let mut properties = holding_properties(account, line)?;
    properties.set("기준 시각", date(as_of));
    finish(holding_key(account, line)?, properties)
}

pub(crate) fn snapshot_row(
    day: &str,
    account: &AccountLabel,
    line: &HoldingLine,
) -> Result<Row, PropertyError> {
    let mut properties = holding_properties(account, line)?;
    properties.set("날짜", date(day));
    let key = format!("{}|{}", key_part(day)?, holding_key(account, line)?);
    finish(key, properties)
}

fn summary_numbers(
    summary: &AccountSummary,
    properties: &mut Properties,
) -> Result<(), PropertyError> {
    let fields = [
        ("총평가금액(원)", summary.total_market_value_krw.as_ref()),
        (CASH_PROPERTY, summary.cash_krw.as_ref()),
        ("총자산(원)", summary.total_assets_krw.as_ref()),
        ("평가 손익(원)", summary.unrealized_pnl_krw.as_ref()),
        ("실현 손익(원)", summary.realized_pnl_krw.as_ref()),
        ("수익률(%)", summary.return_rate.as_ref()),
        (MAX_HOLDING_PROPERTY, summary.max_holding_weight.as_ref()),
        (TOP3_PROPERTY, summary.top3_weight.as_ref()),
        (MAX_SECTOR_PROPERTY, summary.max_sector_weight.as_ref()),
        ("HHI", summary.hhi.as_ref()),
        ("실효 종목 수", summary.effective_holdings.as_ref()),
        ("환율", summary.fx_rate.as_ref()),
        ("오늘 손익(원)", summary.daily_pnl_krw.as_ref()),
    ];
    for (name, value) in fields {
        properties.set(name, number(value)?);
    }
    Ok(())
}

pub(crate) fn summary_row(summary: &AccountSummary) -> Result<Row, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set("날짜", date(summary.date.as_str()))
        .set(ACCOUNT_PROPERTY, select(Some(summary.account.as_str()))?)
        .set("쏠림 상태", select(broker(summary.concentration.as_ref()))?)
        .set(
            "환율 기준 시각",
            summary
                .fx_as_of
                .as_ref()
                .map_or_else(empty_date, |found| date(found.as_str())),
        );
    summary_numbers(summary, &mut properties)?;
    let key = joined_key(&[summary.date.as_str(), summary.account.as_str()])?;
    finish(key, properties)
}

pub(crate) fn transaction_row(trade: &TradeExecution) -> Result<Row, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set(TRADE_TIME_PROPERTY, date(trade.processed_at.as_str()))
        .set(ACCOUNT_PROPERTY, select(Some(trade.account.as_str()))?)
        .set("체결 ID", rich_text(Some(trade.execution_id.as_str()))?)
        .set("종목명", rich_text(Some(trade.name.as_str()))?)
        .set("종목코드", rich_text(Some(trade.symbol.as_str()))?)
        .set("시장", select(Some(&trade.market.to_string()))?)
        .set("방향", select(Some(&trade.side.to_string()))?)
        .set("수량", number(Some(&trade.quantity))?)
        .set("단가", number(Some(&trade.price))?)
        .set("거래 금액", number(Some(&trade.amount))?)
        .set("수수료·세금", number(trade.fee_tax.as_ref())?)
        .set("통화", select(broker(trade.currency.as_ref()))?);
    finish(trade_key(&trade.account, &trade.execution_id)?, properties)
}

pub(crate) fn day_when_midnight(instant: &str) -> &str {
    let Some((day, time)) = instant.split_once('T') else {
        return instant;
    };
    let clock = time
        .strip_suffix('Z')
        .or_else(|| time.rsplit_once(['+', '-']).map(|(clock, _offset)| clock))
        .unwrap_or(time);
    if !clock.is_empty()
        && clock
            .chars()
            .all(|letter| ['0', ':', '.'].contains(&letter))
    {
        day
    } else {
        instant
    }
}

pub(crate) fn trade_key(
    account: &AccountLabel,
    execution_id: &RecordText,
) -> Result<String, PropertyError> {
    joined_key(&[account.as_str(), execution_id.as_str()])
}

pub(crate) fn disclosure_row(item: &DisclosureItem) -> Result<Row, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set(
            "공시 시각",
            date(day_when_midnight(item.published_at.as_str())),
        )
        .set("출처", select(Some(item.source.as_str()))?)
        .set("공시 ID", rich_text(Some(item.id.as_str()))?)
        .set("회사", rich_text(Some(item.company.as_str()))?)
        .set("종목코드", rich_text(optional(item.symbol.as_ref()))?)
        .set("제목", rich_text(Some(item.title.as_str()))?)
        .set("주소", url(item.url.as_str()));
    let key = joined_key(&[item.source.as_str(), item.id.as_str()])?;
    finish(key, properties)
}

pub(crate) fn news_row(item: &NewsItem) -> Result<Row, PropertyError> {
    let symbols = item
        .symbols
        .iter()
        .map(RecordText::as_str)
        .collect::<Vec<&str>>()
        .join(", ");
    let mut properties = Properties::default();
    properties
        .set("게시 시각", date(item.published_at.as_str()))
        .set("출처", select(Some(item.source.as_str()))?)
        .set("기사 ID", rich_text(Some(item.id.as_str()))?)
        .set("제목", rich_text(Some(item.title.as_str()))?)
        .set("주소", url(item.url.as_str()))
        .set(
            "관련 종목",
            rich_text(Some(symbols.as_str()).filter(|joined| !joined.is_empty()))?,
        );
    let key = joined_key(&[item.source.as_str(), item.id.as_str()])?;
    finish(key, properties)
}

pub(crate) fn price_row(price: &DailyPrice) -> Result<Row, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set("날짜", date(price.date.as_str()))
        .set("시장", select(Some(&price.market.to_string()))?)
        .set("종목코드", rich_text(Some(price.symbol.as_str()))?)
        .set("종목명", rich_text(optional(price.name.as_ref()))?)
        .set("시가", number(Some(&price.open))?)
        .set("고가", number(Some(&price.high))?)
        .set("저가", number(Some(&price.low))?)
        .set("종가", number(Some(&price.close))?)
        .set("거래량", number(price.volume.as_ref())?)
        .set("통화", select(broker(price.currency.as_ref()))?);
    let key = joined_key(&[
        price.date.as_str(),
        &price.market.to_string(),
        price.symbol.as_str(),
    ])?;
    finish(key, properties)
}
