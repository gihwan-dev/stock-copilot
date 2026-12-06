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

#[derive(Debug, Clone, Copy)]
struct ParsedLine<'a> {
    section: StatementSection,
    account: &'a UntrustedText,
    amount: Amount,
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

fn simple_return(from: Amount, to: Amount) -> Option<Amount> {
    to.as_decimal()
        .checked_div(from.as_decimal())
        .map(|ratio| saturating_difference(Amount::new(ratio), Amount::new(Decimal::ONE)))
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
        .filter_map(|(previous, current)| simple_return(close_of(previous), close_of(current)))
        .collect()
}

fn risk_adjusted_momentum(bars: &[Candle]) -> Option<Amount> {
    let skip = WindowLength(21);
    let recent = close_back(bars, skip)?;
    let six = close_back(bars, WindowLength(126)).and_then(|base| simple_return(base, recent))?;
    let raw = match close_back(bars, WindowLength(252)).and_then(|base| simple_return(base, recent))
    {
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
    let return_20d = close_back(&bars, WindowLength(20))
        .and_then(|base| simple_return(base, close))
        .map_or(ZERO_AMT, |ratio| {
            round_r4(saturating_product(
                ratio,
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

#[derive(Debug, Clone)]
struct AccountName(String);

impl AccountName {
    fn new(value: &str) -> Self {
        Self(value.to_owned())
    }

    fn as_str(&self) -> &str {
        &self.0
    }
}

fn section_of(label: &UntrustedText) -> StatementSection {
    let prefix = label
        .as_untrusted_str()
        .split_once(':')
        .map_or("", |(head, _)| head.trim());
    match prefix {
        "BS" => StatementSection::BalanceSheet,
        "IS" | "CIS" => StatementSection::Income,
        "CF" => StatementSection::CashFlow,
        _ => StatementSection::Other,
    }
}

fn matching_amount(
    line: &ParsedLine<'_>,
    section: StatementSection,
    name: &AccountName,
) -> Option<Amount> {
    if line.section != section {
        return None;
    }
    let raw = line.account.as_untrusted_str();
    let account = raw.split_once(':').map_or(raw, |(_, rest)| rest);
    account
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .eq(name.as_str().chars())
        .then_some(line.amount)
}

fn first_match(
    lines: &[ParsedLine<'_>],
    section: StatementSection,
    names: &[AccountName],
) -> Option<Amount> {
    names.iter().find_map(|name| {
        lines
            .iter()
            .find_map(|line| matching_amount(line, section, name))
    })
}

fn sum_matches(
    lines: &[ParsedLine<'_>],
    section: StatementSection,
    names: &[AccountName],
) -> Amount {
    names
        .iter()
        .filter_map(|name| first_match(lines, section, std::slice::from_ref(name)))
        .fold(ZERO_AMT, saturating_sum)
}

fn income_accounts(parsed: &[ParsedLine<'_>]) -> Option<(Amount, Amount, Amount)> {
    let income = StatementSection::Income;
    let sales = ["매출액", "수익(매출액)", "영업수익", "매출"].map(AccountName::new);
    let operating = ["영업이익", "영업이익(손실)"].map(AccountName::new);
    let net = [
        "지배기업의소유주에게귀속되는당기순이익",
        "지배기업의소유주에게귀속되는당기순이익(손실)",
        "당기순이익",
        "당기순이익(손실)",
    ]
    .map(AccountName::new);
    Some((
        first_match(parsed, income, &sales)?,
        first_match(parsed, income, &operating)?,
        first_match(parsed, income, &net)?,
    ))
}

fn balance_accounts(parsed: &[ParsedLine<'_>]) -> Option<(Amount, Amount, Amount, Amount)> {
    let balance = StatementSection::BalanceSheet;
    let assets = ["자산총계"].map(AccountName::new);
    let parent_equity = [
        "지배기업의소유주에게귀속되는자본",
        "지배기업소유주지분",
        "자본총계",
    ]
    .map(AccountName::new);
    let cash_names = ["현금및현금성자산"].map(AccountName::new);
    let deposits = ["단기금융상품"].map(AccountName::new);
    let borrowings = [
        "단기차입금",
        "유동성장기부채",
        "유동성장기차입금",
        "장기차입금",
        "사채",
    ]
    .map(AccountName::new);
    let cash = first_match(parsed, balance, &cash_names)?;
    let short_term = first_match(parsed, balance, &deposits).unwrap_or(ZERO_AMT);
    Some((
        first_match(parsed, balance, &assets)?,
        first_match(parsed, balance, &parent_equity)?,
        saturating_sum(cash, short_term),
        sum_matches(parsed, balance, &borrowings),
    ))
}

fn cash_flow_accounts(parsed: &[ParsedLine<'_>]) -> Option<(Amount, Amount)> {
    let cash_flow = StatementSection::CashFlow;
    let operating = ["영업활동현금흐름", "영업활동으로인한현금흐름"].map(AccountName::new);
    let capex = ["유형자산의취득"].map(AccountName::new);
    Some((
        first_match(parsed, cash_flow, &operating)?,
        first_match(parsed, cash_flow, &capex)
            .map_or(ZERO_AMT, |value| Amount::new(value.as_decimal().abs())),
    ))
}

#[must_use]
pub fn extract_annual_financials(lines: &[(UntrustedText, Amount)]) -> FinancialsExtraction {
    let parsed: Vec<ParsedLine<'_>> = lines
        .iter()
        .map(|(label, amount)| ParsedLine {
            section: section_of(label),
            account: label,
            amount: *amount,
        })
        .collect();
    let found = (
        income_accounts(&parsed),
        balance_accounts(&parsed),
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
