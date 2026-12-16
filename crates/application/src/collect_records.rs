use std::fmt;

use crate::collect_values::{
    BrokerText, DecimalText, RecordDate, RecordInstant, RecordText, RecordUrl,
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AccountLabel(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountLabelError {
    Empty,
    TooLong,
    ReservedSeparator,
    AccountNumberLike,
    Unnormalized,
}

impl fmt::Display for AccountLabelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "빈 계좌 이름",
            Self::TooLong => "계좌 이름이 100자를 넘음",
            Self::ReservedSeparator => "계좌 이름에 쉼표(,)나 세로 막대(|)를 쓸 수 없음",
            Self::AccountNumberLike => "계좌번호로 보이는 숫자(구분자를 빼고 숫자 6개 이상)",
            Self::Unnormalized => {
                "계좌 이름에 앞뒤 공백, 연속 공백, 일반 띄어쓰기가 아닌 공백, 조합형 글자, 서식 문자, 전각 문자, 가운뎃점을 쓸 수 없음"
            }
        })
    }
}

impl AccountLabel {
    pub fn try_new(value: String) -> Result<Self, AccountLabelError> {
        if value.trim().is_empty() {
            return Err(AccountLabelError::Empty);
        }
        if value.chars().count() > 100 {
            return Err(AccountLabelError::TooLong);
        }
        if value.contains([',', '|']) {
            return Err(AccountLabelError::ReservedSeparator);
        }
        let digits = value.chars().filter(|letter| letter.is_numeric()).count();
        if digits >= 6 {
            return Err(AccountLabelError::AccountNumberLike);
        }
        let candidate = Self(value);
        candidate.normalized()?;
        Ok(candidate)
    }

    fn normalized(&self) -> Result<(), AccountLabelError> {
        let unnormalized = Err(AccountLabelError::Unnormalized);
        if self.0.trim() != self.0 || self.0.contains("  ") {
            return unnormalized;
        }
        let refused = [
            ('\u{00AD}', '\u{00AD}'),
            ('\u{00B7}', '\u{00B7}'),
            ('\u{0300}', '\u{036F}'),
            ('\u{0600}', '\u{0605}'),
            ('\u{061C}', '\u{061C}'),
            ('\u{06DD}', '\u{06DD}'),
            ('\u{070F}', '\u{070F}'),
            ('\u{0890}', '\u{0891}'),
            ('\u{08E2}', '\u{08E2}'),
            ('\u{180E}', '\u{180E}'),
            ('\u{1100}', '\u{11FF}'),
            ('\u{1AB0}', '\u{1AFF}'),
            ('\u{1DC0}', '\u{1DFF}'),
            ('\u{200B}', '\u{200F}'),
            ('\u{202A}', '\u{202E}'),
            ('\u{2060}', '\u{206F}'),
            ('\u{20D0}', '\u{20FF}'),
            ('\u{302A}', '\u{302F}'),
            ('\u{3099}', '\u{309A}'),
            ('\u{30FB}', '\u{30FB}'),
            ('\u{A960}', '\u{A97F}'),
            ('\u{D7B0}', '\u{D7FF}'),
            ('\u{FE00}', '\u{FE0F}'),
            ('\u{FE20}', '\u{FE2F}'),
            ('\u{FEFF}', '\u{FEFF}'),
            ('\u{FF01}', '\u{FF5E}'),
            ('\u{FFF9}', '\u{FFFB}'),
            ('\u{110BD}', '\u{110BD}'),
            ('\u{110CD}', '\u{110CD}'),
            ('\u{13430}', '\u{1343F}'),
            ('\u{1BCA0}', '\u{1BCA3}'),
            ('\u{1D173}', '\u{1D17A}'),
            ('\u{E0001}', '\u{E0001}'),
            ('\u{E0020}', '\u{E007F}'),
        ];
        if self.0.chars().any(|letter| {
            (letter.is_whitespace() && letter != ' ')
                || letter.is_control()
                || refused
                    .iter()
                    .any(|(low, high)| (*low..=*high).contains(&letter))
        }) {
            return unnormalized;
        }
        Ok(())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarketCode {
    Kr,
    Us,
}

impl fmt::Display for MarketCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Kr => "KR",
            Self::Us => "US",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeSide {
    Buy,
    Sell,
}

impl fmt::Display for TradeSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Buy => "매수",
            Self::Sell => "매도",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldingLine {
    pub name: BrokerText,
    pub symbol: RecordText,
    pub market: MarketCode,
    pub sector: Option<BrokerText>,
    pub quantity: DecimalText,
    pub average_price: DecimalText,
    pub current_price: DecimalText,
    pub market_value_krw: Option<DecimalText>,
    pub cost_krw: Option<DecimalText>,
    pub pnl_krw: Option<DecimalText>,
    pub return_rate: Option<DecimalText>,
    pub weight: Option<DecimalText>,
    pub concentration: Option<BrokerText>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentHoldings {
    pub as_of: RecordInstant,
    pub account: AccountLabel,
    pub holdings: Vec<HoldingLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldingSnapshot {
    pub date: RecordDate,
    pub account: AccountLabel,
    pub holding: HoldingLine,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSummary {
    pub date: RecordDate,
    pub account: AccountLabel,
    pub total_market_value_krw: Option<DecimalText>,
    pub cash_krw: Option<DecimalText>,
    pub total_assets_krw: Option<DecimalText>,
    pub unrealized_pnl_krw: Option<DecimalText>,
    pub realized_pnl_krw: Option<DecimalText>,
    pub return_rate: Option<DecimalText>,
    pub max_holding_weight: Option<DecimalText>,
    pub top3_weight: Option<DecimalText>,
    pub max_sector_weight: Option<DecimalText>,
    pub hhi: Option<DecimalText>,
    pub effective_holdings: Option<DecimalText>,
    pub concentration: Option<BrokerText>,
    pub fx_rate: Option<DecimalText>,
    pub fx_as_of: Option<RecordInstant>,
    pub daily_pnl_krw: Option<DecimalText>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeExecution {
    pub execution_id: RecordText,
    pub processed_at: RecordInstant,
    pub account: AccountLabel,
    pub name: BrokerText,
    pub symbol: RecordText,
    pub market: MarketCode,
    pub side: TradeSide,
    pub quantity: DecimalText,
    pub price: DecimalText,
    pub amount: DecimalText,
    pub fee_tax: Option<DecimalText>,
    pub currency: Option<BrokerText>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeCancel {
    pub account: AccountLabel,
    pub execution_id: RecordText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisclosureItem {
    pub source: RecordText,
    pub id: RecordText,
    pub published_at: RecordInstant,
    pub company: RecordText,
    pub symbol: Option<RecordText>,
    pub title: RecordText,
    pub url: RecordUrl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewsItem {
    pub source: RecordText,
    pub id: RecordText,
    pub published_at: RecordInstant,
    pub title: RecordText,
    pub url: RecordUrl,
    pub symbols: Vec<RecordText>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyPrice {
    pub date: RecordDate,
    pub market: MarketCode,
    pub symbol: RecordText,
    pub name: Option<RecordText>,
    pub open: DecimalText,
    pub high: DecimalText,
    pub low: DecimalText,
    pub close: DecimalText,
    pub volume: Option<DecimalText>,
    pub currency: Option<BrokerText>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectRecord {
    CurrentHoldings(CurrentHoldings),
    HoldingSnapshot(HoldingSnapshot),
    AccountSummary(AccountSummary),
    Transaction(TradeExecution),
    TransactionCancel(TradeCancel),
    Disclosure(DisclosureItem),
    News(NewsItem),
    DailyPrice(DailyPrice),
}
