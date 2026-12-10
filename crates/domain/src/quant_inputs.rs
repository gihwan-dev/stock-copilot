use rust_decimal::Decimal;

use crate::macro_regime::{RoundPlaces, round_banker};
use crate::quant_score::{
    ConsecutiveOperatingLoss, MarketWarningState, QuantPositionRole, QuantSectorBucket,
    QuantStockInput, SecurityEligibility, SettledBarCount, TrendHealth,
};
use crate::volatility_arithmetic::{
    quotient_or, saturating_difference, saturating_product, saturating_sum, square_root,
};
use crate::{Amount, Candle, CandlePeriod, KnownMarket, Ratio, Symbol, UntrustedText};

mod financial_format;
pub use financial_format::{
    extract_annual_financials_for_layout, extract_financial_sector_annuals,
    scoring_statement_layout,
};

const ZERO_AMT: Amount = Amount::new(Decimal::ZERO);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyPriceFeatures {
    pub settled_bars: SettledBarCount,
    pub close_price: Amount,
    pub average_turnover_20d: Amount,
    pub return_20d_pct: Amount,
    pub momentum_risk_adj: Amount,
    pub near_52w_high_ratio: Amount,
    pub volume_flow_20d: Amount,
    pub trend: TrendHealth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnnualFinancials {
    pub revenue: Amount,
    pub operating_income: Amount,
    pub net_income: Amount,
    pub total_assets: Amount,
    pub equity: Amount,
    pub cash_and_short_inv: Amount,
    pub total_debt: Amount,
    pub operating_cash_flow: Amount,
    pub capital_expenditure: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinancialsExtraction {
    Complete(AnnualFinancials),
    MissingCoreAccount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuantStockSources {
    pub symbol: Symbol,
    pub market: KnownMarket,
    pub role: QuantPositionRole,
    pub sector: QuantSectorBucket,
    pub warning: MarketWarningState,
    pub prices: DailyPriceFeatures,
    pub shares_outstanding: Amount,
    pub latest_year: AnnualFinancials,
    pub previous_year: AnnualFinancials,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatementSection {
    BalanceSheet,
    Income,
    CashFlow,
    Other,
}

#[derive(Debug, Clone)]
struct ParsedLine<'a> {
    section: StatementSection,
    account: &'a UntrustedText,
    standard: Option<StandardAccount>,
    amount: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StandardAccount(String);

impl StandardAccount {
    fn new(value: &str) -> Self {
        Self(value.to_owned())
    }
}

#[derive(Debug, Clone, Copy)]
struct WindowLength(usize);

fn round_r4(value: Amount) -> Amount {
    round_banker(value, RoundPlaces::new(4))
}

fn close_of(bar: &Candle) -> Amount {
    bar.values().close().as_money().amount()
}

fn high_of(bar: &Candle) -> Amount {
    bar.values().high().as_money().amount()
}

fn traded_value(bar: &Candle) -> Amount {
    saturating_product(
        close_of(bar),
        Amount::new(bar.values().volume().as_decimal()),
    )
}

fn tail(bars: &[Candle], length: WindowLength) -> &[Candle] {
    bars.get(bars.len().saturating_sub(length.0)..)
        .unwrap_or(bars)
}

fn close_back(bars: &[Candle], back: WindowLength) -> Option<Amount> {
    bars.len()
        .checked_sub(back.0.saturating_add(1))
        .and_then(|position| bars.get(position))
        .map(close_of)
}

fn simple_return(from: Amount, to: Amount) -> Amount {
    saturating_difference(quotient_or(to, from, ZERO_AMT), Amount::new(Decimal::ONE))
}

fn average(values: &[Amount]) -> Amount {
    let sum = values
        .iter()
        .fold(ZERO_AMT, |acc, value| saturating_sum(acc, *value));
    quotient_or(sum, Amount::new(Decimal::from(values.len())), ZERO_AMT)
}

fn sample_stdev(values: &[Amount]) -> Amount {
    let mean = average(values);
    let denominator = Decimal::from(values.iter().skip(1).count());
    let squared = values.iter().fold(ZERO_AMT, |acc, value| {
        let gap = saturating_difference(*value, mean);
        saturating_sum(acc, saturating_product(gap, gap))
    });
    let variance = quotient_or(squared, Amount::new(denominator), ZERO_AMT);
    square_root(Ratio::of_amount(variance))
        .ok()
        .map_or(ZERO_AMT, |root| Amount::new(root.as_decimal()))
}

fn daily_returns(bars: &[Candle]) -> Vec<Amount> {
    bars.iter()
        .zip(bars.iter().skip(1))
        .map(|(previous, current)| simple_return(close_of(previous), close_of(current)))
        .collect()
}

fn risk_adjusted_momentum(bars: &[Candle]) -> Option<Amount> {
    let skip = WindowLength(21);
    let recent = close_back(bars, skip)?;
    let six = simple_return(close_back(bars, WindowLength(126))?, recent);
    let raw = match close_back(bars, WindowLength(252)).map(|base| simple_return(base, recent)) {
        Some(twelve) if bars.len() >= 253 => saturating_product(
            saturating_sum(twelve, six),
            Amount::new(Decimal::new(50, 2)),
        ),
        Some(_) | None => six,
    };
    let sigma = sample_stdev(&daily_returns(tail(bars, WindowLength(61))));
    let scaled = saturating_product(sigma, Amount::new(Decimal::new(158_745, 4)));
    let floor = Decimal::new(15, 2);
    let denominator = Amount::new(scaled.as_decimal().max(floor));
    Some(round_r4(quotient_or(raw, denominator, ZERO_AMT)))
}

fn volume_flow(window: &[Candle]) -> Amount {
    let mut signed = ZERO_AMT;
    let mut total = ZERO_AMT;
    for (previous, current) in window.iter().zip(window.iter().skip(1)) {
        let value = traded_value(current);
        total = saturating_sum(total, value);
        let change = close_of(current)
            .as_decimal()
            .cmp(&close_of(previous).as_decimal());
        signed = match change {
            core::cmp::Ordering::Greater => saturating_sum(signed, value),
            core::cmp::Ordering::Less => saturating_difference(signed, value),
            core::cmp::Ordering::Equal => signed,
        };
    }
    round_r4(quotient_or(signed, total, ZERO_AMT))
}

#[must_use]
pub fn summarize_daily_prices(candles: &[Candle]) -> Option<DailyPriceFeatures> {
    let mut bars: Vec<Candle> = candles
        .iter()
        .filter(|bar| bar.time().period() == CandlePeriod::Daily)
        .cloned()
        .collect();
    bars.sort_by_key(|bar| bar.time().timestamp());
    let close = bars.last().map(close_of)?;
    let last_20: Vec<Amount> = tail(&bars, WindowLength(20))
        .iter()
        .map(traded_value)
        .collect();
    let turnover = round_r4(average(&last_20));
    let return_20d = close_back(&bars, WindowLength(20)).map_or(ZERO_AMT, |base| {
        round_r4(saturating_product(
            simple_return(base, close),
            Amount::new(Decimal::from(100_u32)),
        ))
    });
    let year_high = tail(&bars, WindowLength(252))
        .iter()
        .map(high_of)
        .max_by_key(Amount::as_decimal)
        .unwrap_or(close);
    let near_high = round_r4(quotient_or(close, year_high, ZERO_AMT));
    let sixty: Vec<Amount> = tail(&bars, WindowLength(60)).iter().map(close_of).collect();
    let trend = if close.as_decimal() < average(&sixty).as_decimal() {
        TrendHealth::Broken
    } else {
        TrendHealth::Intact
    };
    Some(DailyPriceFeatures {
        settled_bars: SettledBarCount::new(bars.len()),
        close_price: close,
        average_turnover_20d: turnover,
        return_20d_pct: return_20d,
        momentum_risk_adj: risk_adjusted_momentum(&bars).unwrap_or(ZERO_AMT),
        near_52w_high_ratio: near_high,
        volume_flow_20d: volume_flow(tail(&bars, WindowLength(21))),
        trend,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CashRequirement {
    Required,
    ZeroFallback,
}

#[derive(Debug, Clone)]
struct AccountName(String);

impl AccountName {
    fn new(value: &str) -> Self {
        Self(value.to_owned())
    }

    fn as_str(&self) -> &str {
        &self.0
    }

    fn ascii_roman_numerals() -> [Self; 20] {
        [
            "XVIII", "XIII", "XVII", "VIII", "XII", "XIV", "XVI", "XIX", "III", "VII", "XI", "XV",
            "XX", "II", "IV", "VI", "IX", "I", "V", "X",
        ]
        .map(Self::new)
    }

    fn strip_ascii_roman_prefix(&self) -> Option<Self> {
        if !self.0.starts_with(['I', 'V', 'X']) {
            return None;
        }
        Self::ascii_roman_numerals().into_iter().find_map(|roman| {
            self.0
                .strip_prefix(roman.as_str())
                .and_then(|rest| rest.strip_prefix(['.', ')']))
                .map(Self::new)
        })
    }

    fn strip_leading_footnote(&self) -> Option<Self> {
        for (open, close) in [('(', ')'), ('[', ']')] {
            if let Some(after_open) = self.0.strip_prefix(open)
                && let Some((inner, rest)) = after_open.split_once(close)
                && inner.starts_with('주')
            {
                return Some(Self::new(rest));
            }
        }
        None
    }

    fn strip_footnotes(&self) -> Self {
        let mut out = String::with_capacity(self.0.len());
        let mut rest = self.clone();
        loop {
            if let Some(after) = rest.strip_leading_footnote() {
                rest = after;
                continue;
            }
            let mut chars = rest.0.chars();
            let Some(ch) = chars.next() else {
                break;
            };
            out.push(ch);
            rest = Self::new(chars.as_str());
        }
        Self(out)
    }

    fn strip_enclosed_prefix(&self, pair: BracketPair) -> Option<Self> {
        let (open, close) = match pair {
            BracketPair::Parens => ('(', ')'),
            BracketPair::Square => ('[', ']'),
        };
        let after_open = self.0.strip_prefix(open)?;
        let (inner, rest) = after_open.split_once(close)?;
        let valid_number = !inner.is_empty() && inner.chars().all(|ch| ch.is_ascii_digit());
        let upper = inner.to_ascii_uppercase();
        let valid_roman = (upper.starts_with(['I', 'V', 'X'])
            && Self::ascii_roman_numerals()
                .iter()
                .any(|roman| roman.as_str() == upper.as_str()))
            || (inner.chars().count() == 1
                && inner
                    .chars()
                    .all(|ch| classify_unicode_roman(AccountChar(ch)) == MarkerMatch::Matched));
        let valid_hangul = inner.chars().count() == 1
            && inner
                .chars()
                .all(|ch| classify_hangul_marker(AccountChar(ch)) == MarkerMatch::Matched);
        (valid_number || valid_roman || valid_hangul).then(|| Self::new(rest))
    }

    fn strip_leading_marker(&self) -> Option<Self> {
        let bullets = ['-', '–', '—', '•', '·', '▪', '□', '○', '*'];
        if let Some(rest) = self.0.strip_prefix(|ch| bullets.contains(&ch)) {
            return Some(Self::new(rest));
        }
        if let Some(rest) = self.strip_enclosed_prefix(BracketPair::Parens) {
            return Some(rest);
        }
        if let Some(rest) = self.strip_enclosed_prefix(BracketPair::Square) {
            return Some(rest);
        }
        let mut unicode_chars = self.0.chars();
        if let Some(first) = unicode_chars.next()
            && classify_unicode_roman(AccountChar(first)) == MarkerMatch::Matched
        {
            return Some(Self::new(
                unicode_chars.as_str().trim_start_matches(['.', ')', '·']),
            ));
        }
        if let Some(rest) = self.strip_ascii_roman_prefix() {
            return Some(rest);
        }
        let after_digits = self.0.trim_start_matches(|ch: char| ch.is_ascii_digit());
        if after_digits.len() < self.0.len()
            && let Some(after_sep) = after_digits.strip_prefix(['.', ')'])
        {
            return Some(Self::new(after_sep));
        }
        let mut hangul_chars = self.0.chars();
        if let Some(first) = hangul_chars.next()
            && classify_hangul_marker(AccountChar(first)) == MarkerMatch::Matched
            && let Some(after_sep) = hangul_chars.as_str().strip_prefix(['.', ')'])
        {
            return Some(Self::new(after_sep));
        }
        None
    }

    fn normalize(&self) -> Self {
        let body = self
            .0
            .split_once(':')
            .map_or(self.0.as_str(), |(_, rest)| rest);
        let compact: String = body.chars().filter(|ch| !ch.is_whitespace()).collect();
        let mut current = Self(compact).strip_footnotes();
        while let Some(next) = current.strip_leading_marker() {
            if next.0.is_empty() {
                break;
            }
            current = next;
        }
        current
    }
}

#[derive(Debug, Clone)]
enum AccountPattern {
    Normal(AccountName),
    Loss(AccountName),
}

#[derive(Debug, Clone, Copy)]
struct AccountChar(char);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MarkerMatch {
    Matched,
    Unmatched,
}

#[derive(Debug, Clone, Copy)]
enum BracketPair {
    Parens,
    Square,
}

impl AccountPattern {
    const fn normal(name: AccountName) -> Self {
        Self::Normal(name)
    }

    const fn loss(name: AccountName) -> Self {
        Self::Loss(name)
    }

    const fn name(&self) -> &AccountName {
        match self {
            Self::Normal(name) | Self::Loss(name) => name,
        }
    }
}

fn section_of(label: &UntrustedText) -> StatementSection {
    let head = label
        .as_untrusted_str()
        .split_once(':')
        .map_or("", |(head, _)| head.trim());
    let prefix = head.split_once('@').map_or(head, |(section, _)| section);
    match prefix {
        "BS" => StatementSection::BalanceSheet,
        "IS" | "CIS" => StatementSection::Income,
        "CF" => StatementSection::CashFlow,
        _ => StatementSection::Other,
    }
}

fn standard_account_of(label: &UntrustedText) -> Option<StandardAccount> {
    label
        .as_untrusted_str()
        .split_once(':')
        .and_then(|(head, _)| head.trim().split_once('@'))
        .map(|(_, code)| StandardAccount::new(code))
        .filter(|code| !code.0.is_empty())
}

fn parse_lines(lines: &[(UntrustedText, Amount)]) -> Vec<ParsedLine<'_>> {
    lines
        .iter()
        .map(|(label, amount)| ParsedLine {
            section: section_of(label),
            account: label,
            standard: standard_account_of(label),
            amount: *amount,
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LossSignPolicy {
    NegatePositive,
    KeepSigned,
}

fn classify_unicode_roman(ch: AccountChar) -> MarkerMatch {
    if ('\u{2160}'..='\u{216B}').contains(&ch.0) || ('\u{2170}'..='\u{217B}').contains(&ch.0) {
        MarkerMatch::Matched
    } else {
        MarkerMatch::Unmatched
    }
}

fn classify_hangul_marker(ch: AccountChar) -> MarkerMatch {
    let hangul_markers = [
        '가', '나', '다', '라', '마', '바', '사', '아', '자', '차', '카', '타', '파', '하',
    ];
    if hangul_markers.contains(&ch.0) {
        MarkerMatch::Matched
    } else {
        MarkerMatch::Unmatched
    }
}

fn apply_sign(amount: Amount, pattern: &AccountPattern, policy: LossSignPolicy) -> Amount {
    match (pattern, policy) {
        (AccountPattern::Normal(_), _) | (AccountPattern::Loss(_), LossSignPolicy::KeepSigned) => {
            amount
        }
        (AccountPattern::Loss(_), LossSignPolicy::NegatePositive) => {
            if amount.as_decimal() > Decimal::ZERO {
                saturating_difference(ZERO_AMT, amount)
            } else {
                amount
            }
        }
    }
}

fn matching_amount(
    line: &ParsedLine<'_>,
    section: StatementSection,
    pattern: &AccountPattern,
    policy: LossSignPolicy,
) -> Option<Amount> {
    if line.section != section {
        return None;
    }
    let normalized = AccountName::new(line.account.as_untrusted_str()).normalize();
    normalized
        .as_str()
        .eq_ignore_ascii_case(pattern.name().as_str())
        .then(|| apply_sign(line.amount, pattern, policy))
}

fn first_match_with_policy(
    lines: &[ParsedLine<'_>],
    section: StatementSection,
    patterns: &[AccountPattern],
    policy: LossSignPolicy,
) -> Option<Amount> {
    patterns.iter().find_map(|pattern| {
        lines
            .iter()
            .find_map(|line| matching_amount(line, section, pattern, policy))
    })
}

fn first_match(
    lines: &[ParsedLine<'_>],
    section: StatementSection,
    patterns: &[AccountPattern],
) -> Option<Amount> {
    first_match_with_policy(lines, section, patterns, LossSignPolicy::NegatePositive)
}

fn income_sign_policy(parsed: &[ParsedLine<'_>]) -> LossSignPolicy {
    let has_negative = parsed.iter().any(|line| {
        line.section == StatementSection::Income && line.amount.as_decimal() < Decimal::ZERO
    });
    if has_negative {
        LossSignPolicy::KeepSigned
    } else {
        LossSignPolicy::NegatePositive
    }
}

fn sales_patterns() -> [AccountPattern; 15] {
    [
        "매출액",
        "수익(매출액)",
        "매출액(수익)",
        "영업수익",
        "순영업수익",
        "총영업수익",
        "매출",
        "매출총액",
        "상품매출및제품매출",
        "수익",
        "이자수익",
        "순이자수익",
        "이자수익및수수료수익",
        "보험수익",
        "Revenue",
    ]
    .map(AccountName::new)
    .map(AccountPattern::normal)
}

fn operating_patterns() -> [AccountPattern; 14] {
    [
        AccountPattern::normal(AccountName::new("영업이익")),
        AccountPattern::normal(AccountName::new("영업이익(손실)")),
        AccountPattern::normal(AccountName::new("영업이익(영업손실)")),
        AccountPattern::normal(AccountName::new("영업이익(손실)합계")),
        AccountPattern::normal(AccountName::new("영업손익")),
        AccountPattern::normal(AccountName::new("영업손실(이익)")),
        AccountPattern::normal(AccountName::new("연결영업이익")),
        AccountPattern::normal(AccountName::new("연결영업이익(손실)")),
        AccountPattern::normal(AccountName::new("연결영업손익")),
        AccountPattern::loss(AccountName::new("영업손실")),
        AccountPattern::loss(AccountName::new("연결영업손실")),
        AccountPattern::normal(AccountName::new("계속영업이익(손실)")),
        AccountPattern::loss(AccountName::new("계속영업손실")),
        AccountPattern::normal(AccountName::new("OperatingIncome")),
    ]
}

fn net_income_patterns() -> [AccountPattern; 23] {
    [
        AccountPattern::normal(AccountName::new("지배기업의소유주에게귀속되는당기순이익")),
        AccountPattern::normal(AccountName::new(
            "지배기업의소유주에게귀속되는당기순이익(손실)",
        )),
        AccountPattern::normal(AccountName::new("지배기업의소유주에게귀속되는당기순손익")),
        AccountPattern::loss(AccountName::new("지배기업의소유주에게귀속되는당기순손실")),
        AccountPattern::normal(AccountName::new("지배기업소유주지분순이익")),
        AccountPattern::normal(AccountName::new("지배기업소유주지분순이익(손실)")),
        AccountPattern::normal(AccountName::new("지배기업소유주지분순손익")),
        AccountPattern::loss(AccountName::new("지배기업소유주지분순손실")),
        AccountPattern::normal(AccountName::new("지배기업소유주지분당기순이익")),
        AccountPattern::normal(AccountName::new("지배기업소유주지분당기순이익(손실)")),
        AccountPattern::loss(AccountName::new("지배기업소유주지분당기순손실")),
        AccountPattern::normal(AccountName::new("당기순이익")),
        AccountPattern::normal(AccountName::new("당기순이익(손실)")),
        AccountPattern::normal(AccountName::new("당기순이익(당기순손실)")),
        AccountPattern::normal(AccountName::new("당기순손익")),
        AccountPattern::normal(AccountName::new("연결당기순이익")),
        AccountPattern::normal(AccountName::new("연결당기순이익(손실)")),
        AccountPattern::normal(AccountName::new("연결당기순손익")),
        AccountPattern::loss(AccountName::new("당기순손실")),
        AccountPattern::loss(AccountName::new("연결당기순손실")),
        AccountPattern::normal(AccountName::new("반기순이익(손실)")),
        AccountPattern::normal(AccountName::new("분기순이익(손실)")),
        AccountPattern::normal(AccountName::new("NetIncome")),
    ]
}

fn income_accounts(parsed: &[ParsedLine<'_>]) -> Option<(Amount, Amount, Amount)> {
    let sales = sales_patterns();
    let operating = operating_patterns();
    let net = net_income_patterns();
    let income = StatementSection::Income;
    let sign_policy = income_sign_policy(parsed);
    Some((
        first_match_with_policy(parsed, income, &sales, sign_policy)?,
        first_match_with_policy(parsed, income, &operating, sign_policy)?,
        first_match_with_policy(parsed, income, &net, sign_policy)?,
    ))
}

fn total_debt_from_balance(parsed: &[ParsedLine<'_>]) -> Amount {
    let balance = StatementSection::BalanceSheet;
    let short_term = [AccountPattern::normal(AccountName::new("단기차입금"))];
    let current_long_term = [
        AccountPattern::normal(AccountName::new("유동성장기차입금")),
        AccountPattern::normal(AccountName::new("유동성장기부채")),
    ];
    let current_bonds = [
        AccountPattern::normal(AccountName::new("단기사채")),
        AccountPattern::normal(AccountName::new("유동성사채")),
    ];
    let long_term = [AccountPattern::normal(AccountName::new("장기차입금"))];
    let bonds = [AccountPattern::normal(AccountName::new("사채"))];
    let detail_buckets: [&[AccountPattern]; 5] = [
        &short_term,
        &current_long_term,
        &current_bonds,
        &long_term,
        &bonds,
    ];
    let detail_sum = detail_buckets
        .iter()
        .filter_map(|bucket| first_match(parsed, balance, bucket))
        .fold(ZERO_AMT, saturating_sum);
    if !detail_sum.as_decimal().is_zero() {
        return detail_sum;
    }
    let unified = ["총차입금", "장단기차입금", "차입금", "TotalDebt"]
        .map(AccountName::new)
        .map(AccountPattern::normal);
    first_match(parsed, balance, &unified).unwrap_or(ZERO_AMT)
}

fn balance_accounts(
    parsed: &[ParsedLine<'_>],
    cash_requirement: CashRequirement,
) -> Option<(Amount, Amount, Amount, Amount)> {
    let assets_patterns = ["자산총계", "총자산", "자산합계", "TotalAssets"]
        .map(AccountName::new)
        .map(AccountPattern::normal);
    let equity_patterns = [
        "지배기업의소유주에게귀속되는자본",
        "지배기업소유주지분",
        "지배기업의소유주지분",
        "지배주주지분",
        "자본총계",
        "총자본",
        "자본합계",
        "StockholdersEquity",
    ]
    .map(AccountName::new)
    .map(AccountPattern::normal);
    let cash_bs = [
        "현금및현금성자산",
        "현금및현금성자산등",
        "현금및예치금",
        "현금및유가증권",
        "CashAndCashEquivalents",
    ]
    .map(AccountName::new)
    .map(AccountPattern::normal);
    let cash_cf_fallback = ["기말의현금및현금성자산", "기말현금및현금성자산"]
        .map(AccountName::new)
        .map(AccountPattern::normal);
    let deposits = ["단기금융상품", "단기투자자산"]
        .map(AccountName::new)
        .map(AccountPattern::normal);
    let balance = StatementSection::BalanceSheet;
    let assets = first_match(parsed, balance, &assets_patterns)?;
    let equity = first_match(parsed, balance, &equity_patterns)?;
    let cash_opt = first_match(parsed, balance, &cash_bs)
        .or_else(|| first_match(parsed, StatementSection::CashFlow, &cash_cf_fallback));
    let cash = match (cash_opt, cash_requirement) {
        (Some(found), _) => found,
        (None, CashRequirement::Required) => return None,
        (None, CashRequirement::ZeroFallback) => ZERO_AMT,
    };
    let short_term = first_match(parsed, balance, &deposits).unwrap_or(ZERO_AMT);
    let debt = total_debt_from_balance(parsed);
    Some((assets, equity, saturating_sum(cash, short_term), debt))
}

fn cash_flow_accounts(parsed: &[ParsedLine<'_>]) -> Option<(Amount, Amount)> {
    let operating = [
        AccountPattern::normal(AccountName::new("영업활동현금흐름")),
        AccountPattern::normal(AccountName::new("영업활동으로인한현금흐름")),
        AccountPattern::normal(AccountName::new("영업활동순현금흐름")),
        AccountPattern::normal(AccountName::new("영업활동으로인한순현금흐름")),
        AccountPattern::loss(AccountName::new("영업활동순현금유출")),
        AccountPattern::loss(AccountName::new("영업활동으로인한순현금유출")),
        AccountPattern::normal(AccountName::new("OperatingCashFlow")),
    ];
    let capex = [
        "유형자산의취득",
        "유형자산취득",
        "유무형자산의취득",
        "CapitalExpenditures",
    ]
    .map(AccountName::new)
    .map(AccountPattern::normal);
    let cash_flow = StatementSection::CashFlow;
    Some((
        first_match(parsed, cash_flow, &operating)?,
        first_match(parsed, cash_flow, &capex)
            .map_or(ZERO_AMT, |value| Amount::new(value.as_decimal().abs())),
    ))
}

fn extract_with_cash_requirement(
    lines: &[(UntrustedText, Amount)],
    cash_requirement: CashRequirement,
) -> FinancialsExtraction {
    let parsed = parse_lines(lines);
    let found = (
        income_accounts(&parsed),
        balance_accounts(&parsed, cash_requirement),
        cash_flow_accounts(&parsed),
    );
    let (Some((revenue, ebit, net)), Some((assets, equity, cash, debt)), Some((ocf, capex))) =
        found
    else {
        return FinancialsExtraction::MissingCoreAccount;
    };
    FinancialsExtraction::Complete(AnnualFinancials {
        revenue,
        operating_income: ebit,
        net_income: net,
        total_assets: assets,
        equity,
        cash_and_short_inv: cash,
        total_debt: debt,
        operating_cash_flow: ocf,
        capital_expenditure: capex,
    })
}

#[must_use]
pub fn extract_annual_financials(lines: &[(UntrustedText, Amount)]) -> FinancialsExtraction {
    extract_with_cash_requirement(lines, CashRequirement::Required)
}

#[must_use]
pub fn extract_annual_financials_or_zero_cash(
    lines: &[(UntrustedText, Amount)],
) -> FinancialsExtraction {
    extract_with_cash_requirement(lines, CashRequirement::ZeroFallback)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementLayout {
    General,
    Financial,
}

fn financial_layout_markers() -> [(StatementSection, AccountPattern); 14] {
    let income = StatementSection::Income;
    let balance = StatementSection::BalanceSheet;
    [
        (income, "순이자이익"),
        (income, "이자이익"),
        (income, "순수수료이익"),
        (income, "보험서비스결과"),
        (income, "보험영업수익"),
        (income, "보험수익"),
        (income, "수입수수료"),
        (balance, "예수부채"),
        (balance, "고객예수금"),
        (balance, "보험계약부채"),
        (balance, "책임준비금"),
        (balance, "투자계약부채"),
        (balance, "대출채권"),
        (balance, "신용카드자산"),
    ]
    .map(|(section, name)| (section, AccountPattern::normal(AccountName::new(name))))
}

#[must_use]
pub fn statement_layout(lines: &[(UntrustedText, Amount)]) -> StatementLayout {
    let parsed = parse_lines(lines);
    let financial = financial_layout_markers().iter().any(|(section, pattern)| {
        first_match(&parsed, *section, std::slice::from_ref(pattern)).is_some()
    });
    if financial {
        StatementLayout::Financial
    } else {
        StatementLayout::General
    }
}

#[must_use]
pub fn extract_treasury_stock_abs(lines: &[(UntrustedText, Amount)]) -> Option<Amount> {
    let parsed = parse_lines(lines);
    let patterns = ["TreasuryStock", "자기주식", "자기주식(차감)"]
        .map(AccountName::new)
        .map(AccountPattern::normal);
    first_match(&parsed, StatementSection::BalanceSheet, &patterns)
        .map(|amount| Amount::new(amount.as_decimal().abs()))
        .filter(|amount| amount.as_decimal() > Decimal::ZERO)
}

#[must_use]
pub fn assemble_quant_stock_input(sources: &QuantStockSources) -> QuantStockInput {
    let latest = sources.latest_year;
    let previous = sources.previous_year;
    let both_losses = latest.operating_income.as_decimal() < Decimal::ZERO
        && previous.operating_income.as_decimal() < Decimal::ZERO;
    QuantStockInput {
        symbol: sources.symbol.clone(),
        market: sources.market,
        role: sources.role,
        sector: sources.sector,
        eligibility: SecurityEligibility::CommonOrReit,
        warning: sources.warning,
        settled_bars: sources.prices.settled_bars,
        close_price: sources.prices.close_price,
        market_cap: round_r4(saturating_product(
            sources.prices.close_price,
            sources.shares_outstanding,
        )),
        listed_shares: sources.shares_outstanding,
        average_turnover_20d: sources.prices.average_turnover_20d,
        total_assets_curr: latest.total_assets,
        total_assets_prev: previous.total_assets,
        total_debt: latest.total_debt,
        cash_and_short_inv: latest.cash_and_short_inv,
        equity: latest.equity,
        treasury_stock_abs: None,
        three_year_buyback_and_div: None,
        revenue_ttm: latest.revenue,
        revenue_prev_fy: previous.revenue,
        ebit_ttm: latest.operating_income,
        ebit_prev_fy: previous.operating_income,
        net_income_ttm: latest.net_income,
        ocf_ttm: latest.operating_cash_flow,
        fcf_ttm: saturating_difference(latest.operating_cash_flow, latest.capital_expenditure),
        recent_quarter_growth: None,
        consecutive_loss: if both_losses {
            ConsecutiveOperatingLoss::TwoYearsOrMore
        } else {
            ConsecutiveOperatingLoss::Clear
        },
        share_growth_1y_pct: None,
        return_20d_pct: sources.prices.return_20d_pct,
        momentum_risk_adj: sources.prices.momentum_risk_adj,
        near_52w_high_ratio: sources.prices.near_52w_high_ratio,
        volume_flow_20d: sources.prices.volume_flow_20d,
        trend: sources.prices.trend,
        kr_flow: None,
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::{
        AnnualFinancials, FinancialsExtraction, QuantStockSources, assemble_quant_stock_input,
        extract_annual_financials, summarize_daily_prices,
    };
    use crate::candle::tests::{at, price};
    use crate::{
        AdjustmentBasis, Amount, Candle, CandleObservation, CandlePeriod, CandleStatus, CandleTime,
        ConsecutiveOperatingLoss, Currency, InstrumentId, KnownMarket, MarketWarningState,
        NumericInput, Ohlcv, PriceAdjustment, QuantPositionRole, QuantSectorBucket, Quantity,
        Symbol, TrendHealth, UntrustedText,
    };

    fn amt(value: i64) -> Amount {
        Amount::new(Decimal::from(value))
    }

    fn bar(day: i64, close: i64, volume: i64) -> Candle {
        let close_px = price(&close.to_string(), Currency::Krw);
        Candle::try_new(
            InstrumentId::try_new("sample").expect("식별자"),
            CandleTime::try_new(at(day), CandlePeriod::Daily).expect("일봉"),
            PriceAdjustment::Adjusted(AdjustmentBasis::new(at(10_001))),
            Ohlcv::try_new(
                close_px,
                close_px,
                close_px,
                close_px,
                Quantity::parse(&NumericInput::try_new(&volume.to_string()).expect("길이"))
                    .expect("수량"),
            )
            .expect("OHLCV"),
            CandleObservation::new(at(10_001), CandleStatus::Finalized),
        )
        .expect("봉")
    }

    fn line(label: &str, value: i64) -> (UntrustedText, Amount) {
        (UntrustedText::try_new(label).expect("계정"), amt(value))
    }

    #[test]
    fn daily_features_come_from_actual_bars_not_constants() {
        let rising: Vec<Candle> = (0_i64..260)
            .map(|day| bar(day, 100_i64.saturating_add(day), 10))
            .collect();
        let features = summarize_daily_prices(&rising).expect("일봉 요약");
        assert_eq!(*features.settled_bars.as_usize(), 260);
        assert_eq!(features.close_price.as_decimal(), Decimal::from(359_u32));
        assert_eq!(
            features.average_turnover_20d.as_decimal(),
            Decimal::new(34_950, 1)
        );
        assert_eq!(features.near_52w_high_ratio.as_decimal(), Decimal::ONE);
        assert_eq!(features.volume_flow_20d.as_decimal(), Decimal::ONE);
        assert_eq!(features.trend, TrendHealth::Intact);
        assert!(features.return_20d_pct.as_decimal() > Decimal::from(5_u32));
        assert!(features.momentum_risk_adj.as_decimal() > Decimal::ZERO);

        let falling: Vec<Candle> = (0_i64..260)
            .map(|day| bar(day, 400_i64.saturating_sub(day), 10))
            .collect();
        let down = summarize_daily_prices(&falling).expect("하락 요약");
        assert_eq!(down.trend, TrendHealth::Broken);
        assert_eq!(down.volume_flow_20d.as_decimal(), Decimal::NEGATIVE_ONE);
        assert!(down.near_52w_high_ratio.as_decimal() < Decimal::ONE);
        assert!(down.momentum_risk_adj.as_decimal() < Decimal::ZERO);
        assert!(summarize_daily_prices(&[]).is_none());
    }

    #[test]
    fn dart_accounts_map_to_standard_financials_and_missing_core_is_reported() {
        let lines = vec![
            line("BS: 자산총계", 900),
            line("BS: 현금 및 현금성자산", 80),
            line("BS: 단기금융상품", 20),
            line("BS: 단기차입금", 30),
            line("BS: 사채", 40),
            line("BS: 지배기업의 소유주에게 귀속되는 자본", 500),
            line("BS: 자본총계", 520),
            line("IS: 매출액", 1_000),
            line("IS: 영업이익", 120),
            line("IS: 당기순이익", 90),
            line("CF: 영업활동현금흐름", 150),
            line("CF: 유형자산의 취득", -60),
        ];
        assert_eq!(
            extract_annual_financials(&lines),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(1_000),
                operating_income: amt(120),
                net_income: amt(90),
                total_assets: amt(900),
                equity: amt(500),
                cash_and_short_inv: amt(100),
                total_debt: amt(70),
                operating_cash_flow: amt(150),
                capital_expenditure: amt(60),
            })
        );
        let without_cash_flow: Vec<_> = lines
            .into_iter()
            .filter(|(label, _)| !label.as_untrusted_str().starts_with("CF:"))
            .collect();
        assert_eq!(
            extract_annual_financials(&without_cash_flow),
            FinancialsExtraction::MissingCoreAccount
        );
    }

    #[test]
    fn assembled_input_derives_market_cap_and_leaves_uncollected_values_empty() {
        let bars: Vec<Candle> = (0_i64..260)
            .map(|day| bar(day, 100_i64.saturating_add(day), 10))
            .collect();
        let year = AnnualFinancials {
            revenue: amt(1_000),
            operating_income: amt(-10),
            net_income: amt(5),
            total_assets: amt(900),
            equity: amt(500),
            cash_and_short_inv: amt(100),
            total_debt: amt(70),
            operating_cash_flow: amt(150),
            capital_expenditure: amt(60),
        };
        let input = assemble_quant_stock_input(&QuantStockSources {
            symbol: Symbol::try_new("005930").expect("종목"),
            market: KnownMarket::Kr,
            role: QuantPositionRole::Held,
            sector: QuantSectorBucket::InformationTech,
            warning: MarketWarningState::Clear,
            prices: summarize_daily_prices(&bars).expect("일봉"),
            shares_outstanding: amt(1_000),
            latest_year: year,
            previous_year: year,
        });
        assert_eq!(input.market_cap.as_decimal(), Decimal::from(359_000_u32));
        assert_eq!(input.fcf_ttm.as_decimal(), Decimal::from(90_u32));
        assert_eq!(
            input.consecutive_loss,
            ConsecutiveOperatingLoss::TwoYearsOrMore
        );
        assert!(input.kr_flow.is_none());
        assert!(input.recent_quarter_growth.is_none());
        assert!(input.share_growth_1y_pct.is_none());
        assert!(input.treasury_stock_abs.is_none());
    }

    #[test]
    fn short_and_flat_histories_do_not_invent_momentum() {
        let flat: Vec<Candle> = (0_i64..10).map(|day| bar(day, 100, 10)).collect();
        let tiny = summarize_daily_prices(&flat).expect("짧은 요약");
        assert_eq!(tiny.momentum_risk_adj, amt(0));
        assert_eq!(tiny.return_20d_pct, amt(0));
        assert_eq!(tiny.volume_flow_20d, amt(0));
        assert_eq!(tiny.trend, TrendHealth::Intact);
        let quarter: Vec<Candle> = (0_i64..60)
            .map(|day| bar(day, 100_i64.saturating_add(day), 10))
            .collect();
        assert_eq!(
            summarize_daily_prices(&quarter)
                .expect("60일 요약")
                .momentum_risk_adj,
            amt(0)
        );
        let half_year: Vec<Candle> = (0_i64..200)
            .map(|day| bar(day, 100_i64.saturating_add(day), 10))
            .collect();
        assert!(
            summarize_daily_prices(&half_year)
                .expect("200일 요약")
                .momentum_risk_adj
                .as_decimal()
                > Decimal::ZERO
        );
    }

    #[test]
    fn each_missing_core_account_is_reported_and_unknown_sections_are_ignored() {
        let full = [
            ("BS: 자산총계", 900),
            ("BS: 현금및현금성자산", 80),
            ("BS: 자본총계", 520),
            ("IS: 매출액", 1_000),
            ("IS: 영업이익", 120),
            ("IS: 당기순이익", 90),
            ("CF: 영업활동현금흐름", 150),
            ("XX: 매출액", 5),
        ];
        let complete: Vec<_> = full
            .iter()
            .map(|(label, value)| line(label, *value))
            .collect();
        assert_eq!(
            extract_annual_financials(&complete),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(1_000),
                operating_income: amt(120),
                net_income: amt(90),
                total_assets: amt(900),
                equity: amt(520),
                cash_and_short_inv: amt(80),
                total_debt: amt(0),
                operating_cash_flow: amt(150),
                capital_expenditure: amt(0),
            })
        );
        for missing in [
            "BS: 자산총계",
            "BS: 현금및현금성자산",
            "BS: 자본총계",
            "IS: 매출액",
            "IS: 영업이익",
            "IS: 당기순이익",
        ] {
            let partial: Vec<_> = full
                .iter()
                .filter(|(label, _)| *label != missing)
                .map(|(label, value)| line(label, *value))
                .collect();
            assert_eq!(
                extract_annual_financials(&partial),
                FinancialsExtraction::MissingCoreAccount,
                "{missing}"
            );
        }
    }

    #[test]
    fn a_profitable_latest_year_clears_the_consecutive_loss_flag() {
        let bars: Vec<Candle> = (0_i64..30).map(|day| bar(day, 100, 10)).collect();
        let loss = AnnualFinancials {
            revenue: amt(1_000),
            operating_income: amt(-10),
            net_income: amt(-5),
            total_assets: amt(900),
            equity: amt(500),
            cash_and_short_inv: amt(100),
            total_debt: amt(70),
            operating_cash_flow: amt(150),
            capital_expenditure: amt(60),
        };
        let profit = AnnualFinancials {
            operating_income: amt(10),
            ..loss
        };
        let input = assemble_quant_stock_input(&QuantStockSources {
            symbol: Symbol::try_new("005930").expect("종목"),
            market: KnownMarket::Kr,
            role: QuantPositionRole::Candidate,
            sector: QuantSectorBucket::InformationTech,
            warning: MarketWarningState::Clear,
            prices: summarize_daily_prices(&bars).expect("일봉"),
            shares_outstanding: amt(1_000),
            latest_year: profit,
            previous_year: loss,
        });
        assert_eq!(input.consecutive_loss, ConsecutiveOperatingLoss::Clear);
    }
}

#[cfg(test)]
mod normalization_tests {
    use rust_decimal::Decimal;

    use super::{
        AnnualFinancials, FinancialsExtraction, extract_annual_financials,
        extract_annual_financials_or_zero_cash,
    };
    use crate::{Amount, UntrustedText};

    fn amt(value: i64) -> Amount {
        Amount::new(Decimal::from(value))
    }

    fn line(label: &str, value: i64) -> (UntrustedText, Amount) {
        (UntrustedText::try_new(label).expect("계정"), amt(value))
    }

    #[test]
    fn normalizes_roman_arabic_hangul_prefixes_footnotes_and_cis_split() {
        let lines = vec![
            line("BS: Ⅰ. 자산총계 (주1)", 1_200),
            line("BS: Ⅱ. 지배기업 소유주지분 [주2]", 700),
            line("BS: (1) 현금 및 현금성자산 등", 110),
            line("BS: 1. 단기사채", 40),
            line("BS: 2. 유동성장기부채", 60),
            line("IS: Ⅰ. 수익(매출액) (주3)", 2_000),
            line("IS: Ⅳ. 영업이익(영업손실)", 250),
            line("CIS: Ⅴ. 연결당기순이익(손실)", 180),
            line("CF: 가. 영업활동으로 인한 순현금흐름", 300),
            line("CF: - 유무형자산의 취득", -90),
        ];
        assert_eq!(
            extract_annual_financials(&lines),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(2_000),
                operating_income: amt(250),
                net_income: amt(180),
                total_assets: amt(1_200),
                equity: amt(700),
                cash_and_short_inv: amt(110),
                total_debt: amt(100),
                operating_cash_flow: amt(300),
                capital_expenditure: amt(90),
            })
        );
    }

    #[test]
    fn negates_positive_pure_loss_accounts_and_preserves_already_negative_losses() {
        let positive_loss = vec![
            line("BS: 총자산", 800),
            line("BS: 총자본", 400),
            line("BS: 현금및예치금", 50),
            line("IS: 영업수익", 600),
            line("IS: II. 영업손실", 75),
            line("IS: 지배기업의 소유주에게 귀속되는 당기순손실", 90),
            line("CF: 영업활동순현금유출", 45),
        ];
        assert_eq!(
            extract_annual_financials(&positive_loss),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(600),
                operating_income: amt(-75),
                net_income: amt(-90),
                total_assets: amt(800),
                equity: amt(400),
                cash_and_short_inv: amt(50),
                total_debt: amt(0),
                operating_cash_flow: amt(-45),
                capital_expenditure: amt(0),
            })
        );

        let already_negative = vec![
            line("BS: 총자산", 800),
            line("BS: 총자본", 400),
            line("BS: 현금및예치금", 50),
            line("IS: 영업수익", 600),
            line("IS: 영업손실", -75),
            line("IS: 당기순손실", -90),
            line("CF: 영업활동순현금유출", -45),
        ];
        assert_eq!(
            extract_annual_financials(&already_negative),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(600),
                operating_income: amt(-75),
                net_income: amt(-90),
                total_assets: amt(800),
                equity: amt(400),
                cash_and_short_inv: amt(50),
                total_debt: amt(0),
                operating_cash_flow: amt(-45),
                capital_expenditure: amt(0),
            })
        );
    }

    #[test]
    fn falls_back_to_cf_ending_cash_and_zero_cash_when_requested() {
        let cf_cash = vec![
            line("BS: 자산총계", 900),
            line("BS: 자본총계", 500),
            line("IS: 매출액", 1_000),
            line("IS: 영업이익", 120),
            line("IS: 당기순이익", 90),
            line("CF: 영업활동현금흐름", 150),
            line("CF: 기말의 현금 및 현금성자산", 85),
        ];
        assert_eq!(
            extract_annual_financials(&cf_cash),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(1_000),
                operating_income: amt(120),
                net_income: amt(90),
                total_assets: amt(900),
                equity: amt(500),
                cash_and_short_inv: amt(85),
                total_debt: amt(0),
                operating_cash_flow: amt(150),
                capital_expenditure: amt(0),
            })
        );

        let no_cash = vec![
            line("BS: 자산총계", 900),
            line("BS: 자본총계", 500),
            line("IS: 매출액", 1_000),
            line("IS: 영업이익", 120),
            line("IS: 당기순이익", 90),
            line("CF: 영업활동현금흐름", 150),
        ];
        assert_eq!(
            extract_annual_financials(&no_cash),
            FinancialsExtraction::MissingCoreAccount
        );
        assert_eq!(
            extract_annual_financials_or_zero_cash(&no_cash),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(1_000),
                operating_income: amt(120),
                net_income: amt(90),
                total_assets: amt(900),
                equity: amt(500),
                cash_and_short_inv: amt(0),
                total_debt: amt(0),
                operating_cash_flow: amt(150),
                capital_expenditure: amt(0),
            })
        );
    }

    #[test]
    fn parses_english_sec_labels_and_avoids_double_counting_total_debt() {
        let lines = vec![
            line("BS: TotalAssets", 500_000),
            line("BS: StockholdersEquity", 220_000),
            line("BS: CashAndCashEquivalents", 95_000),
            line("BS: TotalDebt", 80_000),
            line("IS: Revenue", 410_000),
            line("IS: OperatingIncome", 130_000),
            line("IS: NetIncome", 105_000),
            line("CF: OperatingCashFlow", 140_000),
            line("CF: CapitalExpenditures", 25_000),
        ];
        assert_eq!(
            extract_annual_financials(&lines),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(410_000),
                operating_income: amt(130_000),
                net_income: amt(105_000),
                total_assets: amt(500_000),
                equity: amt(220_000),
                cash_and_short_inv: amt(95_000),
                total_debt: amt(80_000),
                operating_cash_flow: amt(140_000),
                capital_expenditure: amt(25_000),
            })
        );
    }

    fn standard_complete(cash: i64, total_debt: i64) -> FinancialsExtraction {
        FinancialsExtraction::Complete(AnnualFinancials {
            revenue: amt(1_000),
            operating_income: amt(120),
            net_income: amt(90),
            total_assets: amt(900),
            equity: amt(500),
            cash_and_short_inv: amt(cash),
            total_debt: amt(total_debt),
            operating_cash_flow: amt(150),
            capital_expenditure: amt(0),
        })
    }

    #[test]
    fn debt_buckets_prevent_double_counting_ignore_financial_liabilities_and_fallback_when_zero() {
        let base = vec![
            line("BS: 자산총계", 900),
            line("BS: 자본총계", 500),
            line("BS: 현금및현금성자산", 100),
            line("BS: 금융부채", 700),
            line("IS: 매출액", 1_000),
            line("IS: 영업이익", 120),
            line("IS: 당기순이익", 90),
            line("CF: 영업활동현금흐름", 150),
        ];
        let mut with_summary_and_details = base.clone();
        with_summary_and_details.extend([
            line("BS: 총차입금", 150),
            line("BS: 차입금", 150),
            line("BS: 단기차입금", 10),
            line("BS: 유동성장기차입금", 20),
            line("BS: 유동성장기부채", 25),
            line("BS: 단기사채", 30),
            line("BS: 유동성사채", 35),
            line("BS: 장기차입금", 40),
            line("BS: 사채", 50),
        ]);
        assert_eq!(
            extract_annual_financials(&with_summary_and_details),
            standard_complete(100, 150)
        );

        let mut fallback_only = base.clone();
        fallback_only.extend([line("BS: 장단기차입금", 210), line("BS: 차입금", 210)]);
        assert_eq!(
            extract_annual_financials(&fallback_only),
            standard_complete(100, 210)
        );

        assert_eq!(extract_annual_financials(&base), standard_complete(100, 0));
    }

    #[test]
    fn normalizes_extended_roman_prefixes_xi_through_xx_and_unicode_xi_xii() {
        let ascii_lines = vec![
            line("BS: 자산총계", 900),
            line("BS: 자본총계", 500),
            line("BS: 현금및현금성자산", 100),
            line("IS: XIII. 매출액", 1_000),
            line("IS: (XIV) 영업이익", 120),
            line("IS: XI. 당기순이익", 90),
            line("CF: XX. 영업활동현금흐름", 150),
        ];
        assert_eq!(
            extract_annual_financials(&ascii_lines),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(1_000),
                operating_income: amt(120),
                net_income: amt(90),
                total_assets: amt(900),
                equity: amt(500),
                cash_and_short_inv: amt(100),
                total_debt: amt(0),
                operating_cash_flow: amt(150),
                capital_expenditure: amt(0),
            })
        );

        let unicode_lines = vec![
            line("BS: 자산총계", 900),
            line("BS: 자본총계", 500),
            line("BS: 현금및현금성자산", 100),
            line("IS: Ⅺ. 매출액", 1_100),
            line("IS: Ⅻ. 영업이익", 130),
            line("IS: (Ⅻ) 당기순이익", 95),
            line("CF: 영업활동현금흐름", 160),
        ];
        assert_eq!(
            extract_annual_financials(&unicode_lines),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(1_100),
                operating_income: amt(130),
                net_income: amt(95),
                total_assets: amt(900),
                equity: amt(500),
                cash_and_short_inv: amt(100),
                total_debt: amt(0),
                operating_cash_flow: amt(160),
                capital_expenditure: amt(0),
            })
        );
    }

    #[test]
    fn normalizes_square_brackets_hangul_enclosed_and_preserves_unmatched_prefixes() {
        let lines = vec![
            line("BS: [1] 자산총계", 900),
            line("BS: (가) 자본총계", 500),
            line("BS: [나] 현금및현금성자산", 100),
            line("IS: (연결) 기타항목", 50),
            line("IS: (미닫힘 기타항목", 40),
            line("IS: -", 10),
            line("IS: 매출액", 1_000),
            line("IS: 영업이익", 120),
            line("IS: 당기순이익", 90),
            line("CF: 영업활동현금흐름", 150),
        ];
        assert_eq!(
            extract_annual_financials(&lines),
            FinancialsExtraction::Complete(AnnualFinancials {
                revenue: amt(1_000),
                operating_income: amt(120),
                net_income: amt(90),
                total_assets: amt(900),
                equity: amt(500),
                cash_and_short_inv: amt(100),
                total_debt: amt(0),
                operating_cash_flow: amt(150),
                capital_expenditure: amt(0),
            })
        );
    }
}

#[cfg(test)]
mod treasury_and_label_tests {
    use rust_decimal::Decimal;

    use super::{
        AnnualFinancials, FinancialsExtraction, extract_annual_financials,
        extract_treasury_stock_abs,
    };
    use crate::{Amount, UntrustedText};

    fn amt(value: i64) -> Amount {
        Amount::new(Decimal::from(value))
    }

    fn line(label: &str, value: i64) -> (UntrustedText, Amount) {
        (UntrustedText::try_new(label).expect("계정"), amt(value))
    }

    #[test]
    fn extracts_treasury_stock_abs_across_signs_sections_zero_and_pattern_priority() {
        assert_eq!(extract_treasury_stock_abs(&[]), None);
        assert_eq!(
            extract_treasury_stock_abs(&[line("BS: 자본잉여금", 500)]),
            None
        );
        assert_eq!(
            extract_treasury_stock_abs(&[
                line("IS: TreasuryStock", 700),
                line("CF: 자기주식", -800),
                line("XX: 자기주식(차감)", -900),
            ]),
            None
        );
        assert_eq!(
            extract_treasury_stock_abs(&[line("BS: TreasuryStock", 0)]),
            None
        );
        assert_eq!(
            extract_treasury_stock_abs(&[line("BS: TreasuryStock", 75_000)]),
            Some(amt(75_000))
        );
        assert_eq!(
            extract_treasury_stock_abs(&[line("BS: 자기주식", -12_500)]),
            Some(amt(12_500))
        );
        assert_eq!(
            extract_treasury_stock_abs(&[line("BS: 자기주식(차감)", -4_200)]),
            Some(amt(4_200))
        );
        assert_eq!(
            extract_treasury_stock_abs(&[
                line("BS: 자기주식", -10_000),
                line("BS: TreasuryStock", -25_000),
            ]),
            Some(amt(25_000))
        );
        assert_eq!(
            extract_treasury_stock_abs(&[
                line("BS: 자기주식", -10_000),
                line("BS: 자기주식", -99_000),
            ]),
            Some(amt(10_000))
        );
    }

    const EXTENDED_INCOME_CASES: [(&str, &str, &str, i64, i64); 8] = [
        (
            "IS: 순영업수익",
            "IS: 영업이익(손실)합계",
            "IS: 지배기업의소유주에게귀속되는당기순손익",
            300,
            200,
        ),
        (
            "IS: 총영업수익",
            "IS: 영업손실(이익)",
            "IS: 지배기업소유주지분순손익",
            300,
            200,
        ),
        (
            "IS: 순이자수익",
            "IS: 연결영업이익",
            "IS: 지배기업소유주지분당기순이익",
            300,
            200,
        ),
        (
            "IS: 이자수익및수수료수익",
            "IS: 연결영업이익(손실)",
            "IS: 지배기업소유주지분당기순이익(손실)",
            300,
            200,
        ),
        (
            "IS: 보험수익",
            "IS: 연결영업손익",
            "IS: 당기순이익(당기순손실)",
            300,
            200,
        ),
        (
            "IS: 매출액",
            "IS: 연결영업손실",
            "IS: 지배기업소유주지분당기순손실",
            -300,
            -200,
        ),
        (
            "IS: 매출액",
            "IS: 계속영업손실",
            "IS: 당기순손익",
            -300,
            200,
        ),
        ("IS: 매출액", "IS: 영업이익", "IS: 연결당기순손익", 300, 200),
    ];

    #[test]
    fn maps_extended_financial_and_loss_income_statement_labels() {
        for (rev_label, op_label, ni_label, expected_op, expected_ni) in EXTENDED_INCOME_CASES {
            let lines = vec![
                line("BS: 자산총계", 900),
                line("BS: 자본총계", 500),
                line("BS: 현금및현금성자산", 100),
                line(rev_label, 1_000),
                line(op_label, 300),
                line(ni_label, 200),
                line("CF: 영업활동현금흐름", 150),
            ];
            assert_eq!(
                extract_annual_financials(&lines),
                FinancialsExtraction::Complete(AnnualFinancials {
                    revenue: amt(1_000),
                    operating_income: amt(expected_op),
                    net_income: amt(expected_ni),
                    total_assets: amt(900),
                    equity: amt(500),
                    cash_and_short_inv: amt(100),
                    total_debt: amt(0),
                    operating_cash_flow: amt(150),
                    capital_expenditure: amt(0),
                }),
                "{rev_label} / {op_label} / {ni_label}"
            );
        }
    }
}

#[cfg(test)]
mod layout_tests;
