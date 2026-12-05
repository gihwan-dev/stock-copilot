use super::fact;
use application::{
    BriefingSource, CandlePriceBasis, InvestorFlowToolView, PricedCandlesView, TrackedInstrument,
};
use domain::{AmountScale, Currency, Money, Timestamp, display_compact_money};

pub(super) fn recent(at: Timestamp, now: Timestamp) -> bool {
    at <= now
        && now
            .utc_seconds()
            .as_i64()
            .checked_sub(*at.utc_seconds().as_i64())
            .is_some_and(|age| age <= 604_800)
}

const fn currency_unit(currency: Currency) -> &'static str {
    match currency {
        Currency::Krw => "원",
        Currency::Usd => "달러",
    }
}

pub(super) fn money(value: Money) -> String {
    let compact = display_compact_money(&value);
    let scale = match compact.scale() {
        AmountScale::One => "",
        AmountScale::TenThousand => "만",
        AmountScale::HundredMillion => "억",
        AmountScale::Trillion => "조",
    };
    format!(
        "{}{scale} {}",
        compact.digits().as_str(),
        currency_unit(compact.currency())
    )
}

fn price(value: Money) -> String {
    format!(
        "{} {}",
        value.amount().as_decimal(),
        currency_unit(value.currency())
    )
}

pub(super) fn candles(
    view: &PricedCandlesView,
    target: &TrackedInstrument,
    at: Timestamp,
) -> Option<BriefingSource> {
    let series = &view.view;
    if series.symbol != target.symbol
        || series.market != target.market
        || !recent(series.collected_at, at)
    {
        return None;
    }
    let mut days = series
        .lines
        .iter()
        .filter(|day| recent(day.opened_at, series.collected_at))
        .collect::<Vec<_>>();
    days.sort_by_key(|day| day.opened_at);
    let latest = days.last()?;
    let (Some(first), basis) = (
        days.first(),
        match view.basis {
            CandlePriceBasis::Adjusted => "수정",
            CandlePriceBasis::Unadjusted => "비수정",
        },
    ) else {
        return None;
    };
    let start = crate::ipc::briefing::kst_iso(first.opened_at)?;
    let end = crate::ipc::briefing::kst_iso(latest.opened_at)?;
    let text = if first.opened_at == latest.opened_at {
        format!(
            "토스증권 {} {basis} 확정 일봉 · {end} 시작 봉 종가 {}",
            target.symbol.as_str(),
            price(latest.close)
        )
    } else {
        format!(
            "토스증권 {} {basis} 확정 일봉 · {start} 시작 봉 종가 {} → {end} 시작 봉 종가 {}",
            target.symbol.as_str(),
            price(first.close),
            price(latest.close)
        )
    };
    fact(text, series.collected_at)
}

pub(super) fn flows(
    view: &InvestorFlowToolView,
    target: &TrackedInstrument,
    at: Timestamp,
) -> Option<BriefingSource> {
    if view.symbol != target.symbol
        || view.market != target.market
        || !recent(view.collected_at, at)
    {
        return None;
    }
    let day = view
        .lines
        .iter()
        .filter(|day| recent(day.trading_date, view.collected_at))
        .filter(|day| day.foreign_net.is_some() || day.institution_net.is_some())
        .max_by_key(|day| day.trading_date)?;
    let metrics = [("외국인", day.foreign_net), ("기관", day.institution_net)]
        .into_iter()
        .filter_map(|(label, value)| Some(format!("{label} 순매수 {}", money(value?))))
        .collect::<Vec<_>>()
        .join(", ");
    fact(
        format!(
            "토스증권 {} 투자자 수급 · {} · {metrics}",
            target.symbol.as_str(),
            crate::ipc::briefing::kst_iso(day.trading_date)?
        ),
        view.collected_at,
    )
}
