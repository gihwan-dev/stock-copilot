use application::{
    AccountLabel, AccountSummary, DailyPrice, DisclosureItem, HoldingLine, NewsItem, RecordText,
    TradeExecution,
};
use serde_json::Value;

use crate::properties::{Properties, PropertyError, date, number, rich_text, select, title, url};
use crate::schema::{ACCOUNT_PROPERTY, KEY_PROPERTY};

#[derive(Debug)]
pub(crate) struct Row {
    pub(crate) key: String,
    pub(crate) properties: Value,
}

fn optional(text: Option<&RecordText>) -> Option<&str> {
    text.map(RecordText::as_str)
}

fn finish(key: String, mut properties: Properties) -> Result<Row, PropertyError> {
    properties.set(KEY_PROPERTY, title(&key)?);
    Ok(Row {
        key,
        properties: properties.into_value(),
    })
}

pub(crate) fn holding_key(account: &AccountLabel, line: &HoldingLine) -> String {
    format!(
        "{}|{}|{}",
        account.as_str(),
        line.market,
        line.symbol.as_str()
    )
}

fn holding_properties(
    account: &AccountLabel,
    line: &HoldingLine,
) -> Result<Properties, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set(ACCOUNT_PROPERTY, select(Some(account.as_str())))
        .set("종목명", rich_text(Some(line.name.as_str())))
        .set("종목코드", rich_text(Some(line.symbol.as_str())))
        .set("시장", select(Some(&line.market.to_string())))
        .set(
            "섹터",
            select(Some(optional(line.sector.as_ref()).unwrap_or("미분류"))),
        )
        .set("수량", number(Some(&line.quantity))?)
        .set("평균 매입가", number(Some(&line.average_price))?)
        .set("현재가", number(Some(&line.current_price))?)
        .set("평가금액(원)", number(line.market_value_krw.as_ref())?)
        .set("매입금액(원)", number(line.cost_krw.as_ref())?)
        .set("원화 손익", number(line.pnl_krw.as_ref())?)
        .set("손익률(%)", number(line.return_rate.as_ref())?)
        .set("비중(%)", number(line.weight.as_ref())?);
    Ok(properties)
}

pub(crate) fn current_holding_row(
    account: &AccountLabel,
    as_of: &str,
    line: &HoldingLine,
) -> Result<Row, PropertyError> {
    let mut properties = holding_properties(account, line)?;
    properties.set("기준 시각", date(as_of));
    finish(holding_key(account, line), properties)
}

pub(crate) fn snapshot_row(
    day: &str,
    account: &AccountLabel,
    line: &HoldingLine,
) -> Result<Row, PropertyError> {
    let mut properties = holding_properties(account, line)?;
    properties.set("날짜", date(day));
    finish(format!("{day}|{}", holding_key(account, line)), properties)
}

pub(crate) fn summary_row(summary: &AccountSummary) -> Result<Row, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set("날짜", date(summary.date.as_str()))
        .set(ACCOUNT_PROPERTY, select(Some(summary.account.as_str())))
        .set(
            "총평가금액(원)",
            number(summary.total_market_value_krw.as_ref())?,
        )
        .set("예수금(원)", number(summary.cash_krw.as_ref())?)
        .set("총자산(원)", number(summary.total_assets_krw.as_ref())?)
        .set(
            "평가 손익(원)",
            number(summary.unrealized_pnl_krw.as_ref())?,
        )
        .set("실현 손익(원)", number(summary.realized_pnl_krw.as_ref())?)
        .set("수익률(%)", number(summary.return_rate.as_ref())?)
        .set(
            "최대 종목 비중(%)",
            number(summary.max_holding_weight.as_ref())?,
        )
        .set("상위 3종목 합(%)", number(summary.top3_weight.as_ref())?)
        .set(
            "최대 섹터 비중(%)",
            number(summary.max_sector_weight.as_ref())?,
        )
        .set("HHI", number(summary.hhi.as_ref())?)
        .set("실효 종목 수", number(summary.effective_holdings.as_ref())?)
        .set(
            "쏠림 상태",
            select(optional(summary.concentration.as_ref())),
        );
    finish(
        format!("{}|{}", summary.date.as_str(), summary.account.as_str()),
        properties,
    )
}

pub(crate) fn transaction_row(trade: &TradeExecution) -> Result<Row, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set("체결 시각", date(trade.executed_at.as_str()))
        .set(ACCOUNT_PROPERTY, select(Some(trade.account.as_str())))
        .set("체결 ID", rich_text(Some(trade.execution_id.as_str())))
        .set("종목명", rich_text(Some(trade.name.as_str())))
        .set("종목코드", rich_text(Some(trade.symbol.as_str())))
        .set("시장", select(Some(&trade.market.to_string())))
        .set("방향", select(Some(&trade.side.to_string())))
        .set("수량", number(Some(&trade.quantity))?)
        .set("단가", number(Some(&trade.price))?)
        .set("거래 금액", number(Some(&trade.amount))?)
        .set("수수료·세금", number(trade.fee_tax.as_ref())?)
        .set("통화", select(optional(trade.currency.as_ref())));
    finish(
        format!("{}|{}", trade.account.as_str(), trade.execution_id.as_str()),
        properties,
    )
}

pub(crate) fn disclosure_row(item: &DisclosureItem) -> Result<Row, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set("공시 시각", date(item.published_at.as_str()))
        .set("출처", select(Some(item.source.as_str())))
        .set("공시 ID", rich_text(Some(item.id.as_str())))
        .set("회사", rich_text(Some(item.company.as_str())))
        .set("종목코드", rich_text(optional(item.symbol.as_ref())))
        .set("제목", rich_text(Some(item.title.as_str())))
        .set("주소", url(item.url.as_str()));
    finish(
        format!("{}|{}", item.source.as_str(), item.id.as_str()),
        properties,
    )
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
        .set("출처", select(Some(item.source.as_str())))
        .set("기사 ID", rich_text(Some(item.id.as_str())))
        .set("제목", rich_text(Some(item.title.as_str())))
        .set("주소", url(item.url.as_str()))
        .set(
            "관련 종목",
            rich_text(Some(symbols.as_str()).filter(|joined| !joined.is_empty())),
        );
    finish(
        format!("{}|{}", item.source.as_str(), item.id.as_str()),
        properties,
    )
}

pub(crate) fn price_row(price: &DailyPrice) -> Result<Row, PropertyError> {
    let mut properties = Properties::default();
    properties
        .set("날짜", date(price.date.as_str()))
        .set("시장", select(Some(&price.market.to_string())))
        .set("종목코드", rich_text(Some(price.symbol.as_str())))
        .set("종목명", rich_text(optional(price.name.as_ref())))
        .set("시가", number(Some(&price.open))?)
        .set("고가", number(Some(&price.high))?)
        .set("저가", number(Some(&price.low))?)
        .set("종가", number(Some(&price.close))?)
        .set("거래량", number(price.volume.as_ref())?)
        .set("통화", select(optional(price.currency.as_ref())));
    finish(
        format!(
            "{}|{}|{}",
            price.date.as_str(),
            price.market,
            price.symbol.as_str()
        ),
        properties,
    )
}
