use crate::{
    BriefingContext, BriefingContextSource, MarketInfo, PortError, PortfolioRepository,
    SystemPortError,
};
use domain::{
    AccountId, BriefingKind, CalendarDate, ClosingChangeBreakdown, ClosingChangeDay,
    ClosingChangeHours, ClosingChangeLine, Currency, DisplayDigits, DisplayPrecision, KnownMarket,
    MarketCalendar, Money, Portfolio, Ratio, SyncOutcome, SyncRecord, Timestamp, UntrustedText,
    closing_change_breakdown, closing_change_day, closing_change_hours, display_money,
    display_percent,
};
use std::fmt::{self, Debug, Formatter};
use std::future::Future;

pub trait ReceivedPortfolios: Send + Sync {
    fn latest_received(
        &self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Option<SyncRecord<Portfolio>>, SystemPortError>> + Send;
}

pub struct ClosingChangeBriefingContext<'a, Inner, Portfolios, Received, Market> {
    pub inner: &'a Inner,
    pub portfolios: &'a Portfolios,
    pub received: &'a Received,
    pub accounts: &'a [AccountId],
    pub market: &'a Market,
}

impl<Inner, Portfolios, Received, Market> Debug
    for ClosingChangeBriefingContext<'_, Inner, Portfolios, Received, Market>
{
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClosingChangeBriefingContext")
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Account,
    Kr,
    Us,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gap {
    NoAccount,
    NeverLoaded,
    LoadFailed,
    AccessBlocked,
    NoHoldings,
    CalendarUnavailable,
    KrNoSession,
    KrNotClosed,
    KrNotRefreshed,
    UsStale,
    NotReceived,
    NotComputable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Day {
    Kr(CalendarDate, ClosingChangeHours),
    UsClosed(CalendarDate, ClosingChangeHours),
    UsOpen(CalendarDate),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Earlier {
    Failed,
    AccessBlocked,
}

fn gap_fact(scope: Scope, gap: Gap) -> Option<UntrustedText> {
    let update = "설정의 상태 화면에서 '보유 종목과 잔고'를 지금 업데이트한 뒤 '장 마감 리뷰'를 지금 업데이트한다.";
    let group = match scope {
        Scope::Account => "",
        Scope::Kr => "국내 종목 ",
        Scope::Us => "미국 종목 ",
    };
    let (reason, lead) = match gap {
        Gap::NoAccount => ("연결된 계좌가 없다.", "설정에서 토스증권 계좌를 연결한다."),
        Gap::NeverLoaded => ("계좌 정보를 아직 받지 못했다.", update),
        Gap::LoadFailed => (
            "가장 최근에 계좌 정보를 받으려던 시도가 실패했고 그 전에 받아 둔 것도 없다. 네트워크 문제이거나 토스증권 응답을 읽지 못한 경우다.",
            update,
        ),
        Gap::AccessBlocked => (
            "토스증권이 이 계좌의 조회를 허용하지 않았고 그 전에 받아 둔 것도 없다.",
            "설정에서 토스증권 연결과 계좌를 확인한다.",
        ),
        Gap::NoHoldings => ("보유 종목이 없다.", "따로 할 일은 없다."),
        Gap::CalendarUnavailable => (
            "장 일정을 확인하지 못해 어느 거래일의 손익인지 정할 수 없다.",
            "토스증권 연결을 확인하고 잠시 뒤 '장 마감 리뷰'를 지금 업데이트한다.",
        ),
        Gap::KrNoSession => (
            "오늘은 국내 장이 열리지 않았다.",
            "따로 할 일은 없다. 다음 거래일 장이 끝난 뒤에 나온다.",
        ),
        Gap::KrNotClosed => (
            "국내 정규장이 아직 끝나지 않았다.",
            "정규장이 끝난 뒤 '장 마감 리뷰'를 지금 업데이트한다.",
        ),
        Gap::KrNotRefreshed => ("국내 정규장이 끝난 뒤에 받은 계좌 정보가 없다.", update),
        Gap::UsStale => (
            "받아 둔 계좌 정보가 가장 최근 미국 정규장이 끝나기 전의 것이라 어느 거래일의 손익인지 정할 수 없다.",
            update,
        ),
        Gap::NotReceived => ("일간 손익을 아직 받지 못했다.", update),
        Gap::NotComputable => (
            "받은 일간 손익의 합계를 계산할 수 없다.",
            "따로 할 일은 없다.",
        ),
    };
    UntrustedText::try_new(&format!(
        "{group}손익 없음: {reason} 사용자가 할 일: {lead}"
    ))
    .ok()
}

fn earlier_fact(earlier: Earlier) -> Option<UntrustedText> {
    let cause = match earlier {
        Earlier::Failed => "실패했다",
        Earlier::AccessBlocked => "토스증권이 허용하지 않았다",
    };
    UntrustedText::try_new(&format!(
        "주의: 가장 최근에 계좌 정보를 받으려던 시도는 {cause}. 이 계좌의 수치는 그 전에 받아 둔 것이다."
    ))
    .ok()
}

fn signed(digits: &DisplayDigits, unit: Currency) -> Option<UntrustedText> {
    let shown = digits.as_str();
    let sign = if shown.starts_with('-')
        || shown
            .chars()
            .all(|character| character == '0' || character == '.')
    {
        ""
    } else {
        "+"
    };
    let suffix = match unit {
        Currency::Krw => "원",
        Currency::Usd => "달러",
    };
    UntrustedText::try_new(&format!("{sign}{shown}{suffix}")).ok()
}

fn money_text(money: &Money) -> Option<UntrustedText> {
    let places = match money.currency() {
        Currency::Krw => 0,
        Currency::Usd => 2,
    };
    let shown = display_money(money, DisplayPrecision::try_new(places).ok()?);
    signed(shown.digits(), money.currency())
}

fn rate_text(rate: &Ratio) -> Option<UntrustedText> {
    let digits = display_percent(rate, DisplayPrecision::try_new(2).ok()?);
    let shown = digits.as_str();
    let sign = if shown.starts_with('-')
        || shown
            .chars()
            .all(|character| character == '0' || character == '.')
    {
        ""
    } else {
        "+"
    };
    UntrustedText::try_new(&format!("{sign}{shown}%")).ok()
}

fn day_text(day: Day) -> Option<UntrustedText> {
    let (lead, date, tail) = match day {
        Day::Kr(date, ClosingChangeHours::RegularOnly) => ("", date, ""),
        Day::Kr(date, ClosingChangeHours::ExtendedPossible) => {
            ("", date, "(시간외 거래 반영 가능)")
        }
        Day::UsClosed(date, ClosingChangeHours::RegularOnly) => ("미국장 ", date, ""),
        Day::UsClosed(date, ClosingChangeHours::ExtendedPossible) => {
            ("미국장 ", date, "(시간외 거래 반영 가능)")
        }
        Day::UsOpen(date) => ("미국장 ", date, " 장중(정규장이 끝나지 않음)"),
    };
    UntrustedText::try_new(&format!(
        "{lead}{:02}-{:02} 거래일{tail}",
        date.month().as_u8(),
        date.day().as_u8()
    ))
    .ok()
}

const fn group(scope: Day) -> Scope {
    match scope {
        Day::Kr(..) => Scope::Kr,
        Day::UsClosed(..) | Day::UsOpen(_) => Scope::Us,
    }
}

fn line_fact(line: &ClosingChangeLine, day: Day) -> Option<UntrustedText> {
    let name = match group(day) {
        Scope::Account | Scope::Kr => "국내 종목",
        Scope::Us => "미국 종목",
    };
    UntrustedText::try_new(&format!(
        "{name} {}: {} 손익 {} ({})",
        line.symbol().as_str(),
        day_text(day)?.as_untrusted_str(),
        money_text(&line.daily().amount())?.as_untrusted_str(),
        rate_text(&line.daily().rate())?.as_untrusted_str()
    ))
    .ok()
}

fn breakdown_facts(breakdown: &ClosingChangeBreakdown, day: Day) -> Vec<UntrustedText> {
    let name = match group(day) {
        Scope::Account | Scope::Kr => "국내 종목",
        Scope::Us => "미국 종목",
    };
    let Some(label) = day_text(day) else {
        return Vec::new();
    };
    let total = money_text(&breakdown.total()).and_then(|amount| {
        UntrustedText::try_new(&format!(
            "{name} {} 손익 합계: {} (종목 {}개)",
            label.as_untrusted_str(),
            amount.as_untrusted_str(),
            breakdown.reported().as_usize()
        ))
        .ok()
    });
    let omitted = match breakdown.omitted().as_usize() {
        0 => None,
        count => money_text(&breakdown.omitted_total()).and_then(|amount| {
            UntrustedText::try_new(&format!(
                "{name} 나머지 {count}개 생략: {} 손익 합계 {}",
                label.as_untrusted_str(),
                amount.as_untrusted_str()
            ))
            .ok()
        }),
    };
    let unreported = match breakdown.unreported().as_usize() {
        0 => None,
        count => UntrustedText::try_new(&format!(
            "{name} {count}개는 일간 손익을 받지 못해 합계에 들어 있지 않다."
        ))
        .ok(),
    };
    total
        .into_iter()
        .chain(
            breakdown
                .listed()
                .iter()
                .filter_map(|line| line_fact(line, day)),
        )
        .chain(omitted)
        .chain(unreported)
        .collect()
}

fn judge(
    market: KnownMarket,
    calendar: Result<&MarketCalendar, &PortError>,
    recorded_at: Timestamp,
    now: Timestamp,
) -> Result<Day, Gap> {
    let known = calendar.map_err(|_error| Gap::CalendarUnavailable)?;
    let received = closing_change_day(known, recorded_at);
    let hours = closing_change_hours(known, recorded_at);
    match market {
        KnownMarket::Kr => match (closing_change_day(known, now), received) {
            (ClosingChangeDay::NoSession(_), _) => Err(Gap::KrNoSession),
            (ClosingChangeDay::BeforeOpen(_) | ClosingChangeDay::InSession(_), _) => {
                Err(Gap::KrNotClosed)
            }
            (ClosingChangeDay::Settled(date), ClosingChangeDay::Settled(_)) => {
                Ok(Day::Kr(date, hours))
            }
            (
                ClosingChangeDay::Settled(_),
                ClosingChangeDay::InSession(_)
                | ClosingChangeDay::BeforeOpen(_)
                | ClosingChangeDay::NoSession(_),
            ) => Err(Gap::KrNotRefreshed),
        },
        KnownMarket::Us => match received {
            ClosingChangeDay::Settled(date)
            | ClosingChangeDay::BeforeOpen(Some(date))
            | ClosingChangeDay::NoSession(Some(date)) => Ok(Day::UsClosed(date, hours)),
            ClosingChangeDay::InSession(date) => Ok(Day::UsOpen(date)),
            ClosingChangeDay::BeforeOpen(None) | ClosingChangeDay::NoSession(None) => {
                Err(Gap::UsStale)
            }
        },
    }
}

struct Calendars {
    kr: Result<MarketCalendar, PortError>,
    us: Result<MarketCalendar, PortError>,
}

fn market_facts(
    record: &SyncRecord<Portfolio>,
    portfolio: &Portfolio,
    market: KnownMarket,
    calendars: &Calendars,
    now: Timestamp,
) -> Vec<UntrustedText> {
    let (currency, scope, calendar) = match market {
        KnownMarket::Kr => (Currency::Krw, Scope::Kr, calendars.kr.as_ref()),
        KnownMarket::Us => (Currency::Usd, Scope::Us, calendars.us.as_ref()),
    };
    let breakdown = match closing_change_breakdown(portfolio.holdings(), currency) {
        Ok(None) => return Vec::new(),
        Ok(Some(value)) => value,
        Err(_error) => return gap_fact(scope, Gap::NotComputable).into_iter().collect(),
    };
    match judge(market, calendar, record.recorded_at(), now) {
        Err(gap) => gap_fact(scope, gap).into_iter().collect(),
        Ok(_) if breakdown.reported().as_usize() == 0 => {
            gap_fact(scope, Gap::NotReceived).into_iter().collect()
        }
        Ok(day) => breakdown_facts(&breakdown, day),
    }
}

fn received(record: &SyncRecord<Portfolio>) -> Option<&Portfolio> {
    match record.outcome() {
        SyncOutcome::Complete(value) | SyncOutcome::Partial(value) => Some(value),
        SyncOutcome::Failed | SyncOutcome::AccessBlocked => None,
    }
}

fn account_facts(
    latest: Option<&SyncRecord<Portfolio>>,
    stored: Option<&SyncRecord<Portfolio>>,
    calendars: &Calendars,
    now: Timestamp,
) -> Vec<UntrustedText> {
    let Some(last) = latest else {
        return gap_fact(Scope::Account, Gap::NeverLoaded)
            .into_iter()
            .collect();
    };
    let earlier = match last.outcome() {
        SyncOutcome::Complete(_) | SyncOutcome::Partial(_) => None,
        SyncOutcome::Failed => Some(Earlier::Failed),
        SyncOutcome::AccessBlocked => Some(Earlier::AccessBlocked),
    };
    let used = match earlier {
        None => Some(last),
        Some(_) => stored,
    };
    let Some((record, portfolio)) = used.and_then(|record| Some((record, received(record)?)))
    else {
        let gap = match earlier {
            Some(Earlier::AccessBlocked) => Gap::AccessBlocked,
            Some(Earlier::Failed) | None => Gap::LoadFailed,
        };
        return gap_fact(Scope::Account, gap).into_iter().collect();
    };
    if portfolio.holdings().is_empty() {
        return gap_fact(Scope::Account, Gap::NoHoldings)
            .into_iter()
            .collect();
    }
    earlier
        .and_then(earlier_fact)
        .into_iter()
        .chain(market_facts(
            record,
            portfolio,
            KnownMarket::Kr,
            calendars,
            now,
        ))
        .chain(market_facts(
            record,
            portfolio,
            KnownMarket::Us,
            calendars,
            now,
        ))
        .collect()
}

async fn closing_change_facts<Portfolios, Received, Market>(
    portfolios: &Portfolios,
    kept: &Received,
    accounts: &[AccountId],
    market: &Market,
    now: Timestamp,
) -> Result<Vec<UntrustedText>, SystemPortError>
where
    Portfolios: PortfolioRepository,
    Received: ReceivedPortfolios,
    Market: MarketInfo,
{
    if accounts.is_empty() {
        return Ok(gap_fact(Scope::Account, Gap::NoAccount)
            .into_iter()
            .collect());
    }
    let calendars = Calendars {
        kr: market.calendar(KnownMarket::Kr).await,
        us: market.calendar(KnownMarket::Us).await,
    };
    let mut facts = Vec::new();
    for (index, account) in accounts.iter().enumerate() {
        let latest = portfolios.latest(account).await?;
        let stored = match latest.as_ref().map(SyncRecord::outcome) {
            Some(SyncOutcome::Failed | SyncOutcome::AccessBlocked) => {
                kept.latest_received(account).await?
            }
            Some(SyncOutcome::Complete(_) | SyncOutcome::Partial(_)) | None => None,
        };
        let lines = account_facts(latest.as_ref(), stored.as_ref(), &calendars, now);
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

impl<Inner, Portfolios, Received, Market> BriefingContextSource
    for ClosingChangeBriefingContext<'_, Inner, Portfolios, Received, Market>
where
    Inner: BriefingContextSource,
    Portfolios: PortfolioRepository,
    Received: ReceivedPortfolios,
    Market: MarketInfo,
{
    async fn context(
        &self,
        kind: BriefingKind,
        now: Timestamp,
    ) -> Result<BriefingContext, SystemPortError> {
        let mut context = self.inner.context(kind, now).await?;
        match kind {
            BriefingKind::ClosingReview => {
                context.code_facts.extend(
                    closing_change_facts(
                        self.portfolios,
                        self.received,
                        self.accounts,
                        self.market,
                        now,
                    )
                    .await?,
                );
            }
            BriefingKind::Morning | BriefingKind::PreUsMarket => {}
        }
        Ok(context)
    }
}
