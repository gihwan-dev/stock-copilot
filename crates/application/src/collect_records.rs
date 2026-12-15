use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordText(String);

impl RecordText {
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AccountLabel(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountLabelError {
    Empty,
    TooLong,
    ReservedSeparator,
    AccountNumberLike,
}

impl fmt::Display for AccountLabelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "빈 계좌 이름",
            Self::TooLong => "계좌 이름이 100자를 넘음",
            Self::ReservedSeparator => "계좌 이름에 쉼표(,)나 세로 막대(|)를 쓸 수 없음",
            Self::AccountNumberLike => "계좌번호로 보이는 숫자(구분자를 빼고 숫자 6개 이상)",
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
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DecimalText(String);

impl DecimalText {
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordDate(String);

impl RecordDate {
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordInstant(String);

impl RecordInstant {
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordUrl(String);

impl RecordUrl {
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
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
    pub name: RecordText,
    pub symbol: RecordText,
    pub market: MarketCode,
    pub sector: Option<RecordText>,
    pub quantity: DecimalText,
    pub average_price: DecimalText,
    pub current_price: DecimalText,
    pub market_value_krw: Option<DecimalText>,
    pub cost_krw: Option<DecimalText>,
    pub pnl_krw: Option<DecimalText>,
    pub return_rate: Option<DecimalText>,
    pub weight: Option<DecimalText>,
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
    pub concentration: Option<RecordText>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeExecution {
    pub execution_id: RecordText,
    pub executed_at: RecordInstant,
    pub account: AccountLabel,
    pub name: RecordText,
    pub symbol: RecordText,
    pub market: MarketCode,
    pub side: TradeSide,
    pub quantity: DecimalText,
    pub price: DecimalText,
    pub amount: DecimalText,
    pub fee_tax: Option<DecimalText>,
    pub currency: Option<RecordText>,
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
    pub currency: Option<RecordText>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectRecord {
    CurrentHoldings(CurrentHoldings),
    HoldingSnapshot(HoldingSnapshot),
    AccountSummary(AccountSummary),
    Transaction(TradeExecution),
    Disclosure(DisclosureItem),
    News(NewsItem),
    DailyPrice(DailyPrice),
}
