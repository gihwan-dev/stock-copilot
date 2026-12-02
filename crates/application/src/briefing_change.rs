use crate::{PortfolioRepository, SystemPortError};
use domain::{
    AccountId, Currency, DisplayPrecision, Holding, Money, OffsetSeconds, Portfolio, Ratio,
    SyncOutcome, SyncRecord, Timestamp, UntrustedText, display_money, display_percent,
};
use std::cmp::Reverse;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangeGap {
    NoAccount,
    NeverLoaded,
    LoadFailed,
    AccessBlocked,
    NotToday,
    NoHoldings,
    NotReported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coverage {
    Whole,
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recency {
    Today,
    Earlier,
}

fn gap_fact(gap: ChangeGap) -> Option<UntrustedText> {
    let (reason, action) = match gap {
        ChangeGap::NoAccount => ("연결된 계좌가 없다.", "설정에서 토스증권 계좌를 연결한다."),
        ChangeGap::NeverLoaded => (
            "계좌 정보를 아직 한 번도 받지 못했다.",
            "설정의 상태 화면에서 '보유 종목과 잔고'를 지금 업데이트한 뒤 '장 마감 리뷰'를 지금 업데이트한다.",
        ),
        ChangeGap::LoadFailed => (
            "마지막으로 계좌 정보를 받으려던 시도가 실패했다.",
            "네트워크를 확인하고 설정의 상태 화면에서 '보유 종목과 잔고'를 지금 업데이트한 뒤 '장 마감 리뷰'를 지금 업데이트한다.",
        ),
        ChangeGap::AccessBlocked => (
            "토스증권이 계좌 조회를 거절했다.",
            "설정에서 토스증권 연결 상태를 확인한다.",
        ),
        ChangeGap::NotToday => (
            "오늘 받은 계좌 정보가 없다. 마지막으로 받은 것은 오늘 이전이다.",
            "설정의 상태 화면에서 '보유 종목과 잔고'를 지금 업데이트한 뒤 '장 마감 리뷰'를 지금 업데이트한다.",
        ),
        ChangeGap::NoHoldings => (
            "보유 종목이 없다.",
            "따로 할 일은 없다. 종목을 보유한 뒤에 오늘 손익이 나온다.",
        ),
        ChangeGap::NotReported => (
            "토스증권이 오늘 손익 수치를 주지 않았다.",
            "잠시 뒤 설정의 상태 화면에서 '보유 종목과 잔고'를 지금 업데이트한 뒤 '장 마감 리뷰'를 지금 업데이트한다.",
        ),
    };
    UntrustedText::try_new(&format!(
        "변동 분해 없음: {reason} 사용자가 할 일: {action}"
    ))
    .ok()
}

fn money_text(money: &Money) -> Option<UntrustedText> {
    let (digits, unit) = match money.currency() {
        Currency::Krw => (0, "원"),
        Currency::Usd => (2, "달러"),
    };
    let shown = display_money(money, DisplayPrecision::try_new(digits).ok()?);
    let value = money.amount().as_decimal();
    let sign = if value.is_sign_positive() && !value.is_zero() {
        "+"
    } else {
        ""
    };
    UntrustedText::try_new(&format!("{sign}{}{unit}", shown.digits().as_str())).ok()
}

fn rate_text(rate: &Ratio) -> Option<UntrustedText> {
    let digits = display_percent(rate, DisplayPrecision::try_new(2).ok()?);
    let value = rate.as_decimal();
    let sign = if value.is_sign_positive() && !value.is_zero() {
        "+"
    } else {
        ""
    };
    UntrustedText::try_new(&format!("{sign}{}%", digits.as_str())).ok()
}

fn total_fact(portfolio: &Portfolio) -> Option<UntrustedText> {
    let daily = portfolio.reported()?.daily_profit_loss()?;
    let krw = money_text(&daily.amounts().amount(Currency::Krw)?)?;
    let usd = daily
        .amounts()
        .amount(Currency::Usd)
        .as_ref()
        .and_then(money_text)
        .map_or_else(String::new, |text| {
            format!(", 달러 종목 {}", text.as_untrusted_str())
        });
    let rate = rate_text(&daily.rate())?;
    UntrustedText::try_new(&format!(
        "오늘 손익(토스증권 집계, 통화별 합산이며 서로 더하지 않는다): 원화 {}{usd}, 전체 손익률 {} (원화 환산 기준)",
        krw.as_untrusted_str(),
        rate.as_untrusted_str()
    ))
    .ok()
}

fn holding_fact(holding: &Holding) -> Option<UntrustedText> {
    let daily = holding.reported()?.daily_profit_loss()?;
    let amount = money_text(&daily.amount())?;
    let rate = rate_text(&daily.rate())?;
    let symbol = holding.instrument().symbol().as_str();
    let label = holding.reported_name().map_or_else(
        || symbol.to_owned(),
        |name| format!("{}({symbol})", name.as_str()),
    );
    UntrustedText::try_new(&format!(
        "종목 {label}: 오늘 손익 {} ({})",
        amount.as_untrusted_str(),
        rate.as_untrusted_str()
    ))
    .ok()
}

fn holding_facts(portfolio: &Portfolio) -> Vec<UntrustedText> {
    let mut moved = portfolio
        .holdings()
        .iter()
        .filter_map(|holding| {
            let daily = holding.reported()?.daily_profit_loss()?;
            Some((Reverse(daily.rate().as_decimal().abs()), holding))
        })
        .collect::<Vec<_>>();
    moved.sort_by_key(|(size, _holding)| *size);
    moved
        .into_iter()
        .take(20)
        .filter_map(|(_size, holding)| holding_fact(holding))
        .collect()
}

fn portfolio_facts(portfolio: &Portfolio, coverage: Coverage) -> Vec<UntrustedText> {
    if portfolio.holdings().is_empty() {
        return gap_fact(ChangeGap::NoHoldings).into_iter().collect();
    }
    let Some(total) = total_fact(portfolio) else {
        return gap_fact(ChangeGap::NotReported).into_iter().collect();
    };
    let partial = match coverage {
        Coverage::Whole => None,
        Coverage::Partial => UntrustedText::try_new(
            "주의: 계좌 정보를 일부만 받아 빠진 종목이나 수치가 있을 수 있다.",
        )
        .ok(),
    };
    std::iter::once(total)
        .chain(holding_facts(portfolio))
        .chain(partial)
        .collect()
}

fn recency(recorded_at: Timestamp, now: Timestamp) -> Recency {
    let kst = OffsetSeconds::new(32_400);
    match (recorded_at.date_at_offset(kst), now.date_at_offset(kst)) {
        (Ok(recorded), Ok(today)) if recorded == today => Recency::Today,
        (Ok(_) | Err(_), Ok(_) | Err(_)) => Recency::Earlier,
    }
}

fn record_facts(latest: Option<&SyncRecord<Portfolio>>, now: Timestamp) -> Vec<UntrustedText> {
    let Some(record) = latest else {
        return gap_fact(ChangeGap::NeverLoaded).into_iter().collect();
    };
    let (portfolio, coverage) = match record.outcome() {
        SyncOutcome::Complete(value) => (value, Coverage::Whole),
        SyncOutcome::Partial(value) => (value, Coverage::Partial),
        SyncOutcome::Failed => return gap_fact(ChangeGap::LoadFailed).into_iter().collect(),
        SyncOutcome::AccessBlocked => {
            return gap_fact(ChangeGap::AccessBlocked).into_iter().collect();
        }
    };
    if recency(record.recorded_at(), now) == Recency::Earlier {
        return gap_fact(ChangeGap::NotToday).into_iter().collect();
    }
    portfolio_facts(portfolio, coverage)
}

pub(crate) async fn closing_change_facts<Portfolios: PortfolioRepository>(
    portfolios: &Portfolios,
    accounts: &[AccountId],
    now: Timestamp,
) -> Result<Vec<UntrustedText>, SystemPortError> {
    if accounts.is_empty() {
        return Ok(gap_fact(ChangeGap::NoAccount).into_iter().collect());
    }
    let mut facts = Vec::new();
    for (index, account) in accounts.iter().enumerate() {
        let record = portfolios.latest(account).await?;
        let lines = record_facts(record.as_ref(), now);
        if accounts.len() == 1 {
            facts.extend(lines);
            continue;
        }
        facts.extend(lines.iter().filter_map(|line| {
            UntrustedText::try_new(&format!(
                "계좌 {}: {}",
                index.saturating_add(1),
                line.as_untrusted_str()
            ))
            .ok()
        }));
    }
    Ok(facts)
}
