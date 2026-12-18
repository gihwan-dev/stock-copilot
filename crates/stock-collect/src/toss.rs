use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use application::{
    BrokerRead, EventBus, MarketInfo, PortError, PortErrorKind, ReadEndpoint, RetryDelay,
    SecretKey, TransactionRead, UnavailableCause,
};
use broker_toss::{
    QueryKey, ReadRequest, ReadRoute, RequestWait, TokenError, TokenManager, TossAccountRead,
    TossEndpoint, TossHttpClient, TossHttpError, TossTimestamp,
};
use domain::{
    AccountId, BrokerAccountKind, BrokerAccountNumberInput, BrokerAccountRow, BrokerAccountRows,
    BrokerAccountTypeCode, BuyingPower, Currency, FxPair, FxRate, FxRateKind, FxSource, Holding,
    InstrumentMappingError, InstrumentMasterEntry, KnownMarket, MarketCalendar, MarketSession,
    MarketState, MasterInstrumentFacts, NumericInput, QuoteInstrument, ReportedPortfolio,
    SavedQuoteInstrument, SectorAssignments, SettlementWindow, SpanSeconds, Symbol, TimeInterval,
    TimeSpan, Timestamp, TransactionFilter, TransactionKind,
};
use serde_json::Value;

use crate::account_guard::{AccountNumbers, Mention, Origin};
use crate::cli::TossOptions;
use crate::dashboard::{AccountState, AccountStates};
use crate::env::{CollectEnvVar, EnvSource};
use crate::exit::CollectExit;
use crate::notion::{CollectPlatform, WallClock};
use crate::secret_store::{EnvSecretStore, SecretPresence};
use crate::sync_report::{NoteEntry, SourceEntry};
use crate::toss_lock::acquire;
use crate::toss_records::{
    Acceptance, AccountFacts, Guard, HeldInstrument, HoldingFigures, Occurrences, OutFile,
    TradeRow, accepted, account_record, calendar_records, cancel_record, current_record, date_text,
    field_shape, held, holding_line, instrument_key, instrument_record, key_of, kst, kst_date,
    kst_instant, price_record, snapshot_record, summary_record, trade_record,
};
use crate::toss_store::{
    Completeness, Counts, LabelBook, LabelFailure, Prune, Store, StoreFailure, prepare_dir,
    recorded_keys,
};
use crate::toss_summary::{
    AccountInputs, Calculated, Gap, RateNeed, calculate, holding_figures, rate_need,
    sector_assignments,
};
use crate::toss_support::{
    CollectAuthority, CollectIssuer, LiveClock, QuietRenewal, collect_instrument_id, market_word,
};
use crate::write_line;

const TRANSACTION_DAYS: u64 = 90;
const RECONCILE_DAYS: u64 = 88;
const SETTLEMENT_LEAD_DAYS: u64 = 7;
const CANDLE_DAYS: u64 = 30;
const RATE_MAX_AGE_DAYS: u64 = 3;
const RATE_LEAD_SECONDS: u64 = 600;

pub struct TossRuntime {
    pub home: Option<PathBuf>,
    pub lock_path: Option<PathBuf>,
    pub clock: Arc<dyn WallClock>,
    pub wait: Arc<dyn RequestWait>,
    pub endpoint: TossEndpoint,
}

impl fmt::Debug for TossRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TossRuntime")
    }
}

#[must_use]
pub fn default_out_dir(home: &Path) -> PathBuf {
    home.join(".local")
        .join("state")
        .join("stock-collect")
        .join("toss")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Failure {
    Denied,
    Limited,
    Network,
    Server,
    Shape,
    Partial,
    Storage,
    Rejected,
    Upstream,
    Unavailable,
    NoAccount,
    LabelsLost,
    AccountMatch,
    NoRate,
    Unweighed,
    NoMaster,
    Unsectored,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Denied => "인증 거부",
            Self::Limited => "요청 한도",
            Self::Network => "네트워크",
            Self::Server => "서버 오류",
            Self::Shape => "응답 형식",
            Self::Partial => "일부만 받음",
            Self::Storage => "저장 실패",
            Self::Rejected => "레코드 거부",
            Self::Upstream => "선행 소스 실패",
            Self::Unavailable => "조회 불가",
            Self::NoAccount => "계좌 없음",
            Self::LabelsLost => "계좌 이름표 분실",
            Self::AccountMatch => "계좌번호 일치",
            Self::NoRate => "환율 없음",
            Self::Unweighed => "비중 계산 못 함",
            Self::NoMaster => "종목 마스터 없음",
            Self::Unsectored => "섹터 배정 못 함",
        })
    }
}

impl From<LabelFailure> for Failure {
    fn from(failure: LabelFailure) -> Self {
        match failure {
            LabelFailure::Lost => Self::LabelsLost,
            LabelFailure::Storage => Self::Storage,
        }
    }
}

impl From<PortError> for Failure {
    fn from(error: PortError) -> Self {
        match error.kind() {
            PortErrorKind::AccessDenied(_)
            | PortErrorKind::Unavailable {
                cause: UnavailableCause::ExpiredToken,
                ..
            } => Self::Denied,
            PortErrorKind::Unavailable {
                cause: UnavailableCause::RateLimited,
                ..
            } => Self::Limited,
            PortErrorKind::Unavailable {
                cause: UnavailableCause::Network,
                ..
            } => Self::Network,
            PortErrorKind::Unavailable {
                cause: UnavailableCause::ServerError | UnavailableCause::Maintenance,
                ..
            } => Self::Server,
            PortErrorKind::InvalidResponse(_) => Self::Shape,
            PortErrorKind::MasterNotReady(_)
            | PortErrorKind::NotFound(_)
            | PortErrorKind::Unsupported(_)
            | PortErrorKind::InvalidRequest(_) => Self::Unavailable,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Holdings,
    Account,
    Transactions,
    DailyPrices,
    Instruments,
    Calendar,
}

impl Source {
    const ALL: [Self; 6] = [
        Self::Holdings,
        Self::Account,
        Self::Transactions,
        Self::DailyPrices,
        Self::Instruments,
        Self::Calendar,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Holdings => "보유 종목",
            Self::Account => "계좌",
            Self::Transactions => "거래 내역",
            Self::DailyPrices => "일봉",
            Self::Instruments => "종목 마스터",
            Self::Calendar => "시장 달력",
        }
    }

    const fn counted(self) -> OutFile {
        match self {
            Self::Holdings => OutFile::HoldingSnapshot,
            Self::Account => OutFile::Account,
            Self::Transactions => OutFile::Transaction,
            Self::DailyPrices => OutFile::DailyPrice,
            Self::Instruments => OutFile::Instrument,
            Self::Calendar => OutFile::MarketCalendar,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Note {
    Cancelled,
    NonStock,
    BeforeClose,
    Unconfirmed,
    Repaired,
    Unwritten,
}

impl Note {
    const fn label(self) -> &'static str {
        match self {
            Self::Cancelled => "취소 반영",
            Self::NonStock => "주식 외",
            Self::BeforeClose => "장 마감 전",
            Self::Unconfirmed => "확인 못 함",
            Self::Repaired => "손상 복구",
            Self::Unwritten => "스냅샷 못 씀",
        }
    }
}

#[derive(Debug)]
struct Outcome {
    source: Source,
    files: BTreeMap<OutFile, Vec<Value>>,
    skipped: usize,
    failures: BTreeSet<Failure>,
    notes: BTreeMap<Note, usize>,
    prunes: Vec<Prune>,
    carry: BTreeSet<String>,
}

impl Outcome {
    fn new(source: Source) -> Self {
        Self {
            source,
            files: BTreeMap::new(),
            skipped: 0,
            failures: BTreeSet::new(),
            notes: BTreeMap::new(),
            prunes: Vec::new(),
            carry: BTreeSet::new(),
        }
    }

    fn failed(source: Source, failure: Failure) -> Self {
        let mut outcome = Self::new(source);
        outcome.fail(failure);
        outcome
    }

    fn fail(&mut self, failure: Failure) {
        let _fresh = self.failures.insert(failure);
    }

    fn note(&mut self, note: Note, count: usize) {
        let total = self.notes.entry(note).or_insert(0);
        *total = total.saturating_add(count);
    }

    fn skip(&mut self) {
        self.skipped = self.skipped.saturating_add(1);
    }

    fn offer(&mut self, file: OutFile, record: Option<Value>) {
        match record {
            Some(value) => {
                let _kept = self.keep(file, Some(value));
            }
            None => self.skip(),
        }
    }

    fn push(&mut self, file: OutFile, value: Value) {
        self.files.entry(file).or_default().push(value);
    }

    fn keep(&mut self, file: OutFile, record: Option<Value>) -> Acceptance {
        match record.map(|value| (accepted(file, &value), value)) {
            Some((Acceptance::Accepted, value)) => {
                self.push(file, value);
                Acceptance::Accepted
            }
            Some((Acceptance::Refused, _)) | None => {
                self.skip();
                self.fail(Failure::Rejected);
                Acceptance::Refused
            }
        }
    }
}

type Reader = TossAccountRead<EnvSecretStore, LiveClock, QuietRenewal>;

#[derive(Debug)]
struct Labelled {
    label: String,
    id: AccountId,
}

#[derive(Debug)]
struct Moment {
    now: Timestamp,
    as_of: String,
    date: String,
}

fn days(count: u64) -> Option<TimeSpan> {
    TimeSpan::try_new(
        SpanSeconds::new(count.checked_mul(86_400)?),
        domain::Nanosecond::new(0),
    )
    .ok()
}

fn accounts(rows: &BrokerAccountRows, book: &mut LabelBook) -> Result<Vec<Labelled>, Failure> {
    let mut ids: Vec<AccountId> = rows
        .rows()
        .iter()
        .filter(|row| match row.kind() {
            BrokerAccountKind::Brokerage => true,
            BrokerAccountKind::OverseasDerivatives
            | BrokerAccountKind::PensionSavings
            | BrokerAccountKind::ReshoringInvestment
            | BrokerAccountKind::Unknown(_) => false,
        })
        .map(|row| row.account().clone())
        .collect();
    if ids.is_empty() {
        return Err(Failure::NoAccount);
    }
    ids.sort_by_key(AccountId::as_i64);
    let seqs: Vec<i64> = ids.iter().map(AccountId::as_i64).collect();
    let labels = book.labels(&seqs)?;
    Ok(ids
        .into_iter()
        .zip(labels)
        .map(|(id, label)| Labelled { label, id })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coverage {
    Full,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Close {
    Closed(String),
    Open,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Segment {
    Regular,
    Other,
}

const fn segment_of(state: MarketState) -> Segment {
    match state {
        MarketState::RegularMarket => Segment::Regular,
        MarketState::Unknown
        | MarketState::Closed
        | MarketState::DayMarket
        | MarketState::PreMarket
        | MarketState::AfterMarket => Segment::Other,
    }
}

fn close_of(calendar: &MarketCalendar, now: Timestamp) -> Close {
    match calendar.state_at(now) {
        MarketState::AfterMarket | MarketState::Closed => {}
        MarketState::Unknown
        | MarketState::DayMarket
        | MarketState::PreMarket
        | MarketState::RegularMarket => return Close::Open,
    }
    let rows = [
        calendar.previous_business_day(),
        calendar.today(),
        calendar.next_business_day(),
    ];
    let regular_ended = |session: &&MarketSession| {
        session
            .sessions()
            .iter()
            .any(|segment| match segment_of(segment.state()) {
                Segment::Regular => segment.session().interval().end() <= now,
                Segment::Other => false,
            })
    };
    let Some(finished) = rows.iter().rev().find(|session| regular_ended(session)) else {
        return Close::Open;
    };
    let next_started = rows
        .iter()
        .filter(|session| session.date() > finished.date())
        .flat_map(|session| session.sessions())
        .any(|segment| segment.session().interval().start() <= now);
    if next_started {
        Close::Open
    } else {
        Close::Closed(date_text(finished.date()))
    }
}

struct AccountRead {
    label: String,
    holdings: Option<(Vec<Holding>, ReportedPortfolio)>,
    krw: Option<BuyingPower>,
    usd: Option<BuyingPower>,
    received: Coverage,
    facts: AccountFacts,
}

impl AccountRead {
    fn rate_need(&self) -> RateNeed {
        match &self.holdings {
            Some((holdings, reported)) => rate_need(holdings, Some(*reported), self.usd),
            None => rate_need(&[], None, self.usd),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Snapshots {
    Write,
    Skip,
}

struct HoldingsPass {
    holdings: Outcome,
    account: Outcome,
    instruments: BTreeMap<(&'static str, String), HeldInstrument>,
    coverage: Coverage,
    closes: BTreeMap<&'static str, Close>,
    reads: Vec<AccountRead>,
    states: AccountStates,
}

impl HoldingsPass {
    fn stale<I: IntoIterator<Item = Failure>>(&mut self, label: &str, failures: I) {
        let entry = self
            .states
            .entry(label.to_owned())
            .or_insert_with(|| AccountState::Stale(BTreeSet::new()));
        match entry {
            AccountState::Stale(found) => found.extend(failures),
            AccountState::Fresh => *entry = AccountState::Stale(failures.into_iter().collect()),
        }
    }

    fn fresh(&mut self, label: &str) {
        self.states
            .entry(label.to_owned())
            .or_insert(AccountState::Fresh);
    }

    fn close_of(&self, instrument: Option<&HeldInstrument>) -> Close {
        instrument
            .and_then(|found| self.closes.get(found.market))
            .cloned()
            .unwrap_or(Close::Unknown)
    }

    fn snapshot_of(
        &self,
        holding: &Holding,
        label: &str,
        moment: &Moment,
        line: Option<Value>,
    ) -> (Close, Option<Value>) {
        let close = self.close_of(held(holding).as_ref());
        let date = match &close {
            Close::Closed(date) => date.clone(),
            Close::Open | Close::Unknown => moment.date.clone(),
        };
        let snapshot = line
            .map(|value| snapshot_record(&date, label, &value))
            .filter(|value| match accepted(OutFile::HoldingSnapshot, value) {
                Acceptance::Accepted => true,
                Acceptance::Refused => false,
            });
        (close, snapshot)
    }

    fn check(&mut self, holding: &Holding, label: &str, moment: &Moment) -> Coverage {
        let line = holding_line(holding, &HoldingFigures::default());
        let (_close, snapshot) = self.snapshot_of(holding, label, moment, line.clone());
        match (held(holding), line, snapshot) {
            (Some(found), Some(_), Some(_)) => {
                let _previous = self
                    .instruments
                    .insert((found.market, found.symbol.clone()), found);
                Coverage::Full
            }
            (_, _, None) | (_, None, _) | (None, _, _) => Coverage::Missing,
        }
    }

    fn check_all(&mut self, holdings: &[Holding], label: &str, moment: &Moment) {
        for holding in holdings {
            match self.check(holding, label, moment) {
                Coverage::Full => {}
                Coverage::Missing => self.coverage = Coverage::Missing,
            }
        }
    }

    fn rows_of(
        &mut self,
        holdings: &[Holding],
        (label, moment): (&str, &Moment),
        figures: &dyn Fn(&Holding) -> HoldingFigures,
    ) -> Rows {
        let mut rows = Rows {
            lines: Vec::new(),
            snapshots: Vec::new(),
            coverage: Coverage::Full,
        };
        for holding in holdings {
            let line = holding_line(holding, &figures(holding));
            let (close, snapshot) = self.snapshot_of(holding, label, moment, line.clone());
            let taken = line.zip(snapshot).zip(held(holding));
            if let Some(((found, accepted_snapshot), _instrument)) = taken {
                rows.lines.push(found);
                rows.snapshots.push((close, accepted_snapshot));
            } else {
                self.holdings.skip();
                self.holdings.fail(Failure::Rejected);
                rows.coverage = Coverage::Missing;
            }
        }
        rows
    }

    fn snapshots(&mut self, snapshots: Vec<(Close, Value)>, plan: Snapshots) {
        for (close, snapshot) in snapshots {
            match (close, plan) {
                (Close::Closed(_), Snapshots::Write) => {
                    self.holdings.push(OutFile::HoldingSnapshot, snapshot);
                }
                (Close::Closed(_), Snapshots::Skip) => self.holdings.note(Note::Unwritten, 1),
                (Close::Open, _) => self.holdings.note(Note::BeforeClose, 1),
                (Close::Unknown, _) => self.holdings.fail(Failure::Upstream),
            }
        }
    }

    fn rate_need(&self) -> RateNeed {
        self.reads
            .iter()
            .map(AccountRead::rate_need)
            .fold(RateNeed::Unneeded, RateNeed::with)
    }

    fn gaps(
        &mut self,
        read: &AccountRead,
        (calculated, sectors, cover): (Option<&Calculated>, Option<&SectorAssignments>, &Cover),
        (rows, current): (&Rows, &Value),
    ) -> Vec<Failure> {
        let mut found = Vec::new();
        match (read.received, calculated.map(|known| known.gap)) {
            (Coverage::Missing, _) | (Coverage::Full, Some(Gap::Whole)) => {}
            (Coverage::Full, None) => found.push(Failure::Shape),
            (Coverage::Full, Some(Gap::NoRate)) => found.push(Failure::NoRate),
            (Coverage::Full, Some(Gap::Unweighed)) => found.push(Failure::Unweighed),
        }
        match (rows.coverage, accepted(OutFile::CurrentHoldings, current)) {
            (Coverage::Full, Acceptance::Accepted) => {}
            (Coverage::Missing, _) => found.push(Failure::Rejected),
            (Coverage::Full, Acceptance::Refused) => {
                self.holdings.skip();
                self.holdings.fail(Failure::Rejected);
                found.push(Failure::Rejected);
            }
        }
        let held_now = read
            .holdings
            .as_ref()
            .map_or(&[][..], |(held_now, _)| held_now);
        if held_now
            .iter()
            .filter_map(held)
            .any(|instrument| !cover.confirms(&instrument))
        {
            found.push(Failure::NoMaster);
        }
        if sectors.is_none() {
            found.push(Failure::Unsectored);
        }
        found
    }

    fn settle(
        &mut self,
        read: &AccountRead,
        moment: &Moment,
        known: (Option<&Calculated>, Option<&SectorAssignments>, &Cover),
        figures: &dyn Fn(&Holding) -> HoldingFigures,
    ) {
        let Some((held_now, _reported)) = &read.holdings else {
            return;
        };
        let rows = self.rows_of(held_now, (&read.label, moment), figures);
        let current = current_record(&moment.as_of, &read.label, &rows.lines);
        let mut found = self.gaps(read, known, (&rows, &current));
        let summary = known
            .0
            .map(|calculated| summary_record(&moment.date, &read.label, &calculated.summary));
        match summary
            .as_ref()
            .map(|record| accepted(OutFile::AccountSummary, record))
        {
            Some(Acceptance::Refused) => {
                self.account.skip();
                found.push(Failure::Rejected);
            }
            Some(Acceptance::Accepted) | None => {}
        }
        match read.received {
            Coverage::Full => self.account.push(
                OutFile::Account,
                account_record(&moment.as_of, &read.label, &read.facts),
            ),
            Coverage::Missing => {}
        }
        match (read.received, found.is_empty(), summary) {
            (Coverage::Full, true, Some(record)) => {
                self.snapshots(rows.snapshots, Snapshots::Write);
                self.holdings.push(OutFile::CurrentHoldings, current);
                self.account.push(OutFile::AccountSummary, record);
                self.fresh(&read.label);
            }
            (Coverage::Full, true, None)
            | (Coverage::Full, false, _)
            | (Coverage::Missing, _, _) => {
                self.stale(&read.label, found.iter().copied());
                self.snapshots(rows.snapshots, Snapshots::Skip);
                for failure in found {
                    self.account.fail(failure);
                }
                match key_of(OutFile::CurrentHoldings, &current) {
                    Some(key) => {
                        let _fresh = self.holdings.carry.insert(key);
                    }
                    None => self.holdings.fail(Failure::Shape),
                }
            }
        }
    }

    fn build(
        &mut self,
        moment: &Moment,
        rate: Option<FxRate>,
        (sectors, cover): (Option<&SectorAssignments>, &Cover),
    ) {
        let fallback = SectorAssignments::default();
        let assigned = match sectors {
            Some(found) => found,
            None => &fallback,
        };
        self.reads.reverse();
        while let Some(owned) = self.reads.pop() {
            let read = &owned;
            let calculated = match (&read.holdings, read.krw, read.usd) {
                (Some((held_now, reported)), Some(krw), Some(usd)) => calculate(
                    &AccountInputs {
                        holdings: held_now.clone(),
                        reported: Some(*reported),
                        krw,
                        usd,
                    },
                    rate,
                    assigned,
                ),
                (None, _, _) | (_, None, _) | (_, _, None) => None,
            };
            let allocation = calculated.as_ref().map(|found| &found.allocation);
            let figures = |holding: &Holding| holding_figures(holding, rate, allocation, assigned);
            self.settle(
                read,
                moment,
                (calculated.as_ref(), sectors, cover),
                &figures,
            );
        }
    }
}

struct Rows {
    lines: Vec<Value>,
    snapshots: Vec<(Close, Value)>,
    coverage: Coverage,
}

const fn cash_word(currency: Currency) -> &'static str {
    match currency {
        Currency::Krw => "krw",
        Currency::Usd => "usd",
    }
}

async fn cash(reader: &Reader, id: &AccountId, read: &mut AccountRead) -> BTreeSet<Failure> {
    let mut failures = BTreeSet::new();
    for currency in [Currency::Krw, Currency::Usd] {
        let failure = match reader.buying_power(id, currency).await {
            Ok(power) => match power.money() {
                Ok(amount) => {
                    let _previous = read.facts.cash.insert(cash_word(currency), amount);
                    match currency {
                        Currency::Krw => read.krw = Some(power),
                        Currency::Usd => read.usd = Some(power),
                    }
                    continue;
                }
                Err(_) => Failure::Shape,
            },
            Err(error) => Failure::from(error),
        };
        let _fresh = failures.insert(failure);
    }
    failures
}

async fn holdings(
    reader: &Reader,
    list: &[Labelled],
    moment: &Moment,
    closes: BTreeMap<&'static str, Close>,
) -> HoldingsPass {
    let mut pass = HoldingsPass {
        holdings: Outcome::new(Source::Holdings),
        account: Outcome::new(Source::Account),
        instruments: BTreeMap::new(),
        coverage: Coverage::Full,
        closes,
        reads: Vec::new(),
        states: AccountStates::new(),
    };
    for entry in list {
        let mut read = AccountRead {
            label: entry.label.clone(),
            holdings: None,
            krw: None,
            usd: None,
            received: Coverage::Full,
            facts: AccountFacts::default(),
        };
        match reader.holdings(&entry.id).await {
            Ok(observation) => {
                read.facts.reported = Some(*observation.reported());
                let held_now = observation.holdings().to_vec();
                pass.check_all(&held_now, &entry.label, moment);
                read.holdings = Some((held_now, *observation.reported()));
            }
            Err(error) => {
                pass.holdings.fail(error.into());
                pass.account.fail(error.into());
                pass.stale(&entry.label, [error.into()]);
                pass.coverage = Coverage::Missing;
                read.received = Coverage::Missing;
            }
        }
        for failure in cash(reader, &entry.id, &mut read).await {
            pass.account.fail(failure);
            pass.stale(&entry.label, [failure]);
            read.received = Coverage::Missing;
        }
        pass.reads.push(read);
    }
    pass
}

fn settlement_window(now: Timestamp) -> Option<SettlementWindow> {
    let (back, ahead) = days(TRANSACTION_DAYS).zip(days(SETTLEMENT_LEAD_DAYS))?;
    let from = now.checked_sub(back).ok()?.date_at_offset(kst()).ok()?;
    let to = now.checked_add(ahead).ok()?.date_at_offset(kst()).ok()?;
    SettlementWindow::try_new(from, to).ok()
}

async fn transactions(reader: &Reader, list: &[Labelled], moment: &Moment) -> Outcome {
    let mut outcome = Outcome::new(Source::Transactions);
    let period = settlement_window(moment.now);
    let kinds = TransactionFilter::only(vec![TransactionKind::Buy, TransactionKind::Sell]).ok();
    let (Some(window), Some(filter)) = (period, kinds) else {
        outcome.fail(Failure::Unavailable);
        return outcome;
    };
    let cutoff = days(RECONCILE_DAYS)
        .and_then(|span| moment.now.checked_sub(span).ok())
        .and_then(kst_date);
    for entry in list {
        let (rows, read) = match reader.transactions(&entry.id, window, &filter).await {
            Ok(TransactionRead::Complete(observation)) => {
                (observation.rows().observed_rows().to_vec(), Coverage::Full)
            }
            Ok(TransactionRead::Incomplete(partial)) => {
                outcome.fail(Failure::Partial);
                (
                    partial
                        .received
                        .iter()
                        .flat_map(|batch| batch.observed_rows().iter().cloned())
                        .collect(),
                    Coverage::Missing,
                )
            }
            Err(error) => {
                outcome.fail(error.into());
                (Vec::new(), Coverage::Missing)
            }
        };
        let taken = take_trades(&mut outcome, &entry.label, &rows);
        match (read, taken.coverage, cutoff.clone()) {
            (Coverage::Full, Coverage::Full, Some(from)) => outcome.prunes.push(Prune {
                account: entry.label.clone(),
                from,
                keep: taken.keep,
                guards: taken.guards,
            }),
            (Coverage::Full | Coverage::Missing, Coverage::Full | Coverage::Missing, _) => {}
        }
    }
    outcome
}

struct Taken {
    keep: BTreeSet<String>,
    guards: Vec<Guard>,
    coverage: Coverage,
}

impl Taken {
    fn hold(&mut self, guard: Option<Guard>) {
        match guard {
            Some(found) => self.guards.push(found),
            None => self.coverage = Coverage::Missing,
        }
    }
}

fn take_trades(
    outcome: &mut Outcome,
    label: &str,
    rows: &[application::ObservedTransaction],
) -> Taken {
    let mut seen = Occurrences::default();
    let mut taken = Taken {
        keep: BTreeSet::new(),
        guards: Vec::new(),
        coverage: Coverage::Full,
    };
    for row in rows {
        match trade_record(label, row, &mut seen) {
            TradeRow::Row(value, guard) => {
                let key = key_of(OutFile::Transaction, &value);
                match (outcome.keep(OutFile::Transaction, Some(value)), key) {
                    (Acceptance::Accepted, Some(found)) => {
                        let _fresh = taken.keep.insert(found);
                    }
                    (Acceptance::Accepted, None) | (Acceptance::Refused, _) => taken.hold(guard),
                }
            }
            TradeRow::Other => outcome.skip(),
            TradeRow::NonStock => {
                outcome.skip();
                outcome.note(Note::NonStock, 1);
            }
            TradeRow::Broken(guard) => {
                outcome.skip();
                outcome.fail(Failure::Shape);
                taken.hold(guard);
            }
        }
    }
    taken
}

fn quote_instrument(instrument: &HeldInstrument) -> Option<QuoteInstrument> {
    let market = match instrument.market {
        "KR" => KnownMarket::Kr,
        "US" => KnownMarket::Us,
        _ => return None,
    };
    QuoteInstrument::restore_from_saved_state(SavedQuoteInstrument {
        market,
        currency: instrument.currency,
        symbol: Symbol::try_new(&instrument.symbol).ok()?,
        instrument_id: collect_instrument_id(instrument.market, &instrument.symbol)?,
    })
    .ok()
}

async fn daily_prices(
    reader: &Reader,
    instruments: &BTreeMap<(&'static str, String), HeldInstrument>,
    moment: &Moment,
) -> Outcome {
    let mut outcome = Outcome::new(Source::DailyPrices);
    let Some(window) = days(CANDLE_DAYS)
        .and_then(|span| moment.now.checked_sub(span).ok())
        .and_then(|start| TimeInterval::try_new(start, moment.now).ok())
    else {
        outcome.fail(Failure::Unavailable);
        return outcome;
    };
    for instrument in instruments.values() {
        let Some(quote) = quote_instrument(instrument) else {
            outcome.fail(Failure::Unavailable);
            continue;
        };
        match reader.history_daily_candles(&quote, window).await {
            Ok(candles) => {
                for candle in &candles {
                    outcome.offer(OutFile::DailyPrice, price_record(instrument, candle));
                }
            }
            Err(error) => outcome.fail(error.into()),
        }
    }
    outcome
}

fn take_entry(outcome: &mut Outcome, market: KnownMarket, entry: &InstrumentMasterEntry) {
    match entry {
        InstrumentMasterEntry::Available(instrument) => {
            let _kept = outcome.keep(
                OutFile::Instrument,
                Some(instrument_record(market_word(market), instrument)),
            );
        }
        InstrumentMasterEntry::Unavailable { source, .. } => {
            outcome.note(Note::Unconfirmed, 1);
            let _fresh = outcome.carry.insert(instrument_key(
                market_word(source.market()),
                source.symbol().as_str(),
            ));
        }
    }
}

#[derive(Debug)]
enum Recorded {
    Known(BTreeSet<String>),
    Unreadable,
}

#[derive(Debug)]
struct Cover {
    reached: BTreeSet<&'static str>,
    listed: BTreeSet<String>,
    unconfirmed: BTreeSet<String>,
    recorded: Recorded,
}

impl Cover {
    const fn new(recorded: Recorded) -> Self {
        Self {
            reached: BTreeSet::new(),
            listed: BTreeSet::new(),
            unconfirmed: BTreeSet::new(),
            recorded,
        }
    }

    fn vanished(&self, key: &str) -> bool {
        let before = match &self.recorded {
            Recorded::Known(keys) => keys.contains(key),
            Recorded::Unreadable => true,
        };
        before && !self.listed.contains(key)
    }

    fn confirms(&self, instrument: &HeldInstrument) -> bool {
        let key = instrument_key(instrument.market, &instrument.symbol);
        self.reached.contains(instrument.market)
            && !self.unconfirmed.contains(&key)
            && !self.vanished(&key)
    }

    fn vanished_held<'held>(
        &self,
        holdings: impl Iterator<Item = &'held Holding>,
    ) -> BTreeSet<String> {
        holdings
            .filter_map(held)
            .map(|instrument| instrument_key(instrument.market, &instrument.symbol))
            .filter(|key| self.vanished(key))
            .collect()
    }

    fn take(&mut self, market: KnownMarket, entries: &[InstrumentMasterEntry]) {
        let word = market_word(market);
        let _reached = self.reached.insert(word);
        for entry in entries {
            match entry {
                InstrumentMasterEntry::Available(instrument) => {
                    let _fresh = self
                        .listed
                        .insert(instrument_key(word, instrument.row().symbol.as_str()));
                }
                InstrumentMasterEntry::Unavailable {
                    source,
                    reason: InstrumentMappingError::Retired,
                } => {
                    let _fresh = self.listed.insert(instrument_key(
                        market_word(source.market()),
                        source.symbol().as_str(),
                    ));
                }
                InstrumentMasterEntry::Unavailable { source, .. } => {
                    let key =
                        instrument_key(market_word(source.market()), source.symbol().as_str());
                    let _listed = self.listed.insert(key.clone());
                    let _fresh = self.unconfirmed.insert(key);
                }
            }
        }
    }
}

async fn instruments(
    reader: &Reader,
    recorded: Recorded,
) -> (Outcome, Vec<InstrumentMasterEntry>, Cover) {
    let mut outcome = Outcome::new(Source::Instruments);
    let mut kept = Vec::new();
    let mut cover = Cover::new(recorded);
    for market in [KnownMarket::Kr, KnownMarket::Us] {
        if outcome.failures.contains(&Failure::Denied) {
            break;
        }
        match reader
            .instrument_master(&CollectAuthority, &CollectIssuer, market)
            .await
        {
            Ok(master) => {
                for entry in master.entries() {
                    take_entry(&mut outcome, market, entry);
                }
                kept.extend_from_slice(master.entries());
                cover.take(market, master.entries());
            }
            Err(error) => outcome.fail(error.into()),
        }
    }
    (outcome, kept, cover)
}

struct CalendarPass {
    outcome: Outcome,
    closes: BTreeMap<&'static str, Close>,
}

async fn calendars(reader: &Reader, now: Timestamp) -> CalendarPass {
    let mut pass = CalendarPass {
        outcome: Outcome::new(Source::Calendar),
        closes: BTreeMap::new(),
    };
    for market in [KnownMarket::Kr, KnownMarket::Us] {
        if pass.outcome.failures.contains(&Failure::Denied) {
            break;
        }
        match reader.calendar(market).await {
            Ok(calendar) => {
                for record in calendar_records(market_word(market), &calendar) {
                    let _kept = pass.outcome.keep(OutFile::MarketCalendar, record);
                }
                let _previous = pass
                    .closes
                    .insert(market_word(market), close_of(&calendar, now));
            }
            Err(error) => pass.outcome.fail(error.into()),
        }
    }
    pass
}

enum Listing {
    Ask,
    Known(BrokerAccountRows),
}

async fn listed(
    reader: &Reader,
    opened: Result<LabelBook, Failure>,
    listing: Listing,
) -> Result<Vec<Labelled>, Failure> {
    let mut book = opened?;
    let rows = match listing {
        Listing::Ask => reader.accounts().await.map_err(Failure::from)?,
        Listing::Known(rows) => rows,
    };
    accounts(&rows, &mut book)
}

struct ReadSources {
    pass: HoldingsPass,
    trades: Outcome,
    prices: Outcome,
}

enum Sources {
    Read(Box<ReadSources>),
    Failed(Vec<Outcome>),
}

impl Sources {
    fn denied(&self) -> Denial {
        let outcomes: Vec<&Outcome> = match self {
            Self::Read(read) => vec![
                &read.pass.holdings,
                &read.pass.account,
                &read.trades,
                &read.prices,
            ],
            Self::Failed(found) => found.iter().collect(),
        };
        if outcomes
            .iter()
            .any(|outcome| outcome.failures.contains(&Failure::Denied))
        {
            Denial::Denied
        } else {
            Denial::Allowed
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Denial {
    Denied,
    Allowed,
}

async fn account_sources(
    reader: &Reader,
    moment: &Moment,
    (book, listing): (Result<LabelBook, Failure>, Listing),
    closes: BTreeMap<&'static str, Close>,
) -> Sources {
    match listed(reader, book, listing).await {
        Ok(list) => {
            let pass = holdings(reader, &list, moment, closes).await;
            let mut prices = daily_prices(reader, &pass.instruments, moment).await;
            match pass.coverage {
                Coverage::Missing => prices.fail(Failure::Upstream),
                Coverage::Full => {}
            }
            let trades = transactions(reader, &list, moment).await;
            Sources::Read(Box::new(ReadSources {
                pass,
                trades,
                prices,
            }))
        }
        Err(failure) => {
            let upstream = match failure {
                Failure::Denied => Failure::Denied,
                Failure::Limited
                | Failure::Network
                | Failure::Server
                | Failure::Shape
                | Failure::Partial
                | Failure::Storage
                | Failure::Rejected
                | Failure::Upstream
                | Failure::Unavailable
                | Failure::NoAccount
                | Failure::LabelsLost
                | Failure::AccountMatch
                | Failure::NoRate
                | Failure::Unweighed
                | Failure::NoMaster
                | Failure::Unsectored => Failure::Upstream,
            };
            Sources::Failed(vec![
                Outcome::failed(Source::Holdings, failure),
                Outcome::failed(Source::Account, failure),
                Outcome::failed(Source::Transactions, failure),
                Outcome::failed(Source::DailyPrices, upstream),
            ])
        }
    }
}

async fn usable_rate(
    reader: &Reader,
    pass: &mut HoldingsPass,
    now: Timestamp,
    denial: Denial,
) -> Option<FxRate> {
    match (pass.rate_need(), denial) {
        (RateNeed::Unneeded, _) => None,
        (RateNeed::Needed, Denial::Denied) => {
            pass.account.fail(Failure::NoRate);
            None
        }
        (RateNeed::Needed, Denial::Allowed) => match fx_rate(reader, now).await {
            Ok(rate) => Some(rate),
            Err(_failure) => {
                pass.account.fail(Failure::NoRate);
                None
            }
        },
    }
}

async fn gather(
    reader: &Reader,
    moment: &Moment,
    (book, listing, recorded): (Result<LabelBook, Failure>, Listing, Recorded),
) -> (Vec<Outcome>, AccountStates) {
    let calendar = calendars(reader, moment.now).await;
    let sources = if calendar.outcome.failures.contains(&Failure::Denied) {
        Sources::Failed(
            [
                Source::Holdings,
                Source::Account,
                Source::Transactions,
                Source::DailyPrices,
            ]
            .map(|source| Outcome::failed(source, Failure::Denied))
            .into_iter()
            .collect(),
        )
    } else {
        account_sources(reader, moment, (book, listing), calendar.closes).await
    };
    let denial = sources.denied();
    let (mut master, entries, cover) = match denial {
        Denial::Denied => (
            Outcome::failed(Source::Instruments, Failure::Denied),
            Vec::new(),
            Cover::new(recorded),
        ),
        Denial::Allowed => instruments(reader, recorded).await,
    };
    let (mut outcomes, states) = match sources {
        Sources::Read(read) => {
            let ReadSources {
                mut pass,
                trades,
                prices,
            } = *read;
            let rate = usable_rate(reader, &mut pass, moment.now, denial).await;
            let sectors = sector_assignments(&entries, moment.now);
            master.carry.extend(
                cover.vanished_held(
                    pass.reads
                        .iter()
                        .filter_map(|account| account.holdings.as_ref())
                        .flat_map(|(held_now, _reported)| held_now.iter()),
                ),
            );
            pass.build(moment, rate, (sectors.as_ref(), &cover));
            let HoldingsPass {
                holdings,
                account,
                states,
                ..
            } = pass;
            (vec![holdings, account, trades, prices], states)
        }
        Sources::Failed(found) => (found, AccountStates::new()),
    };
    outcomes.push(master);
    outcomes.push(calendar.outcome);
    (outcomes, states)
}

fn fail<Err: Write>(err: &mut Err, message: &str, exit: CollectExit) -> CollectExit {
    write_line(err, message);
    exit
}

pub(crate) fn keys_ready(store: &EnvSecretStore) -> SecretPresence {
    if [SecretKey::TossClientId, SecretKey::TossClientSecret]
        .into_iter()
        .all(|key| match store.presence(key) {
            SecretPresence::Present => true,
            SecretPresence::Absent => false,
        })
    {
        SecretPresence::Present
    } else {
        SecretPresence::Absent
    }
}

pub(crate) fn missing_keys_message() -> String {
    let names = [CollectEnvVar::TossClientId, CollectEnvVar::TossClientSecret]
        .map(|variable| format!("{variable}({})", variable.keychain_name()))
        .join(", ");
    format!(
        "토스 연결 키 {names}가 없거나 비어 있습니다. `secret run <키체인 이름>=<환경 변수> -- stock-collect toss`로 넘기세요. 토스에 요청하지 않았습니다."
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placement {
    Outside,
    InsideRepository,
    ParentSteps,
}

pub(crate) fn placement(dir: &Path) -> Placement {
    if dir.components().any(|part| match part {
        Component::ParentDir => true,
        Component::Prefix(_) | Component::RootDir | Component::CurDir | Component::Normal(_) => {
            false
        }
    }) {
        return Placement::ParentSteps;
    }
    let Ok(absolute) = std::path::absolute(dir) else {
        return Placement::InsideRepository;
    };
    let Some(base) = absolute
        .ancestors()
        .find(|ancestor| std::fs::symlink_metadata(ancestor).is_ok())
        .and_then(|ancestor| std::fs::canonicalize(ancestor).ok())
    else {
        return Placement::InsideRepository;
    };
    let marked = base
        .ancestors()
        .chain(absolute.ancestors())
        .any(|ancestor| {
            [".git", "Cargo.toml"]
                .iter()
                .any(|marker| std::fs::symlink_metadata(ancestor.join(marker)).is_ok())
        });
    if marked {
        Placement::InsideRepository
    } else {
        Placement::Outside
    }
}

struct Prepared {
    runtime: TossRuntime,
    out_dir: PathBuf,
    lock_path: PathBuf,
    started: Timestamp,
}

fn prepare<P: CollectPlatform, Err: Write>(
    options: &TossOptions,
    platform: &P,
    err: &mut Err,
) -> Result<Prepared, CollectExit> {
    let unavailable = "토스 수집을 실행할 환경을 준비하지 못했습니다. 토스에 요청하지 않았습니다.";
    let Some(runtime) = platform.toss_runtime() else {
        return Err(fail(err, unavailable, CollectExit::RuntimeUnavailable));
    };
    let Some(out_dir) = options
        .out_dir
        .clone()
        .or_else(|| runtime.home.as_deref().map(default_out_dir))
    else {
        return Err(fail(
            err,
            "홈 폴더를 알 수 없어 출력 폴더를 정하지 못했습니다. --out-dir <폴더>를 주세요.",
            CollectExit::ConfigInvalid,
        ));
    };
    let Some(lock_path) = runtime.lock_path.clone() else {
        return Err(fail(err, unavailable, CollectExit::RuntimeUnavailable));
    };
    let Ok(started) = runtime.clock.read() else {
        return Err(fail(
            err,
            "시스템 시계를 읽지 못했습니다. 토스에 요청하지 않았습니다.",
            CollectExit::ClockUnavailable,
        ));
    };
    match placement(&out_dir) {
        Placement::Outside => {}
        Placement::InsideRepository => {
            return Err(fail(
                err,
                "출력 폴더가 git 작업 사본(또는 Cargo 작업 공간) 안에 있어 실제 계좌 데이터를 쓰지 않습니다. 저장소 밖 폴더를 --out-dir로 주세요. 토스에 요청하지 않았습니다.",
                CollectExit::ConfigInvalid,
            ));
        }
        Placement::ParentSteps => {
            return Err(fail(
                err,
                "출력 폴더 경로에 `..`가 있어 실제 위치를 확정할 수 없습니다. `..` 없는 절대 경로를 --out-dir로 주세요. 토스에 요청하지 않았습니다.",
                CollectExit::ConfigInvalid,
            ));
        }
    }
    if prepare_dir(&out_dir).is_err() {
        return Err(fail(
            err,
            "출력 폴더를 만들거나 쓸 수 없습니다. 토스에 요청하지 않았습니다.",
            CollectExit::OutputFailed,
        ));
    }
    Ok(Prepared {
        runtime,
        out_dir,
        lock_path,
        started,
    })
}

fn reader(prepared: &Prepared, store: EnvSecretStore, clock: &LiveClock) -> Option<Reader> {
    let client = TossHttpClient::new(
        &prepared.runtime.endpoint,
        Arc::new(clock.clone()),
        Arc::clone(&prepared.runtime.wait),
    )
    .ok()?;
    let master = MasterInstrumentFacts::try_new(Vec::new()).ok()?;
    Some(
        TossAccountRead::new(
            TokenManager::new(
                client,
                store,
                clock.clone(),
                QuietRenewal,
                Arc::new(EventBus::default()),
            ),
            clock.clone(),
            master,
        )
        .showing_unmatched_holdings(),
    )
}

#[derive(Debug)]
struct Line {
    source: Source,
    counts: Counts,
    skipped: usize,
    failures: BTreeSet<Failure>,
    notes: BTreeMap<Note, usize>,
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let failure = if self.failures.is_empty() {
            "없음".to_owned()
        } else {
            self.failures
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<String>>()
                .join("·")
        };
        write!(
            f,
            "{}: 새 항목 {}, 건너뜀 {}",
            self.source.label(),
            self.counts.added,
            self.counts.present.saturating_add(self.skipped)
        )?;
        for (note, count) in &self.notes {
            if *count > 0 {
                write!(f, ", {} {count}", note.label())?;
            }
        }
        write!(f, ", 실패 {failure}")
    }
}

impl Line {
    fn entry(&self) -> SourceEntry {
        SourceEntry {
            source: self.source.label().to_owned(),
            line: self.to_string(),
            added: Some(self.counts.added),
            received: None,
            skipped: self.counts.present.saturating_add(self.skipped),
            notes: self
                .notes
                .iter()
                .filter(|(_note, count)| **count > 0)
                .map(|(note, count)| NoteEntry {
                    label: note.label().to_owned(),
                    count: *count,
                })
                .collect(),
            failures: self.failures.iter().map(ToString::to_string).collect(),
            remarks: Vec::new(),
        }
    }
}

fn screen(outcome: &mut Outcome, guard: &AccountNumbers) {
    let mut dropped = 0_usize;
    for (file, records) in &mut outcome.files {
        let before = records.len();
        let kind = *file;
        records.retain(|record| {
            match guard.mentions_value(record, Origin::Toss, |fields, field| {
                field_shape(kind, fields, field)
            }) {
                Mention::Clear => true,
                Mention::Found => false,
            }
        });
        dropped = dropped.saturating_add(before.saturating_sub(records.len()));
    }
    if dropped > 0 {
        outcome.skipped = outcome.skipped.saturating_add(dropped);
        outcome.fail(Failure::AccountMatch);
    }
}

fn withdraw_cancelled(store: &mut Store, prunes: &[Prune]) -> Result<usize, StoreFailure> {
    let evidence: Vec<Value> = store
        .withdrawn(OutFile::Transaction, prunes)?
        .iter()
        .filter_map(cancel_record)
        .collect();
    if !evidence.is_empty() {
        let _counts = store.save(
            OutFile::TransactionCancel,
            &evidence,
            Completeness::Partial,
            &BTreeSet::new(),
        )?;
    }
    store.prune(OutFile::Transaction, prunes)
}

fn store_outcomes(dir: &Path, outcomes: Vec<Outcome>, guard: Option<&AccountNumbers>) -> Vec<Line> {
    let mut store = Store::open(dir);
    let mut lines = Vec::new();
    for mut outcome in outcomes {
        if let Some(numbers) = guard {
            screen(&mut outcome, numbers);
        }
        let completeness = if outcome.failures.is_empty() {
            Completeness::Whole
        } else {
            Completeness::Partial
        };
        if !outcome.prunes.is_empty() {
            match withdraw_cancelled(&mut store, &outcome.prunes) {
                Ok(removed) => outcome.note(Note::Cancelled, removed),
                Err(_) => outcome.fail(Failure::Storage),
            }
        }
        let mut files: BTreeSet<OutFile> = outcome.files.keys().copied().collect();
        let _counted_file = files.insert(outcome.source.counted());
        let mut saved = BTreeMap::new();
        for file in files.iter().copied() {
            let records = match (outcome.files.remove(&file), completeness) {
                (Some(found), _) => found,
                (None, Completeness::Partial) => continue,
                (None, Completeness::Whole) => Vec::new(),
            };
            match store.save(file, &records, completeness, &outcome.carry) {
                Ok(counts) => {
                    let _previous = saved.insert(file, counts);
                }
                Err(_) => outcome.fail(Failure::Storage),
            }
        }
        let counted = match saved.get(&outcome.source.counted()) {
            Some(found) => *found,
            None => Counts::default(),
        };
        let repaired = files.iter().fold(0_usize, |total, file| {
            total.saturating_add(store.repaired(*file))
        });
        outcome.note(Note::Repaired, repaired);
        lines.push(Line {
            source: outcome.source,
            counts: counted,
            skipped: outcome.skipped,
            failures: outcome.failures,
            notes: outcome.notes,
        });
    }
    if store.commit().is_err() {
        for line in &mut lines {
            let _fresh = line.failures.insert(Failure::Storage);
        }
    }
    lines
}

fn verdict(lines: &[Line]) -> CollectExit {
    let failed = lines
        .iter()
        .filter(|line| !line.failures.is_empty())
        .count();
    if failed == 0 {
        CollectExit::Success
    } else if failed == lines.len() {
        CollectExit::TossFailed
    } else {
        CollectExit::LoadPartiallyFailed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Off,
    Fetch,
}

#[derive(Debug)]
pub(crate) struct Checked {
    pub(crate) guard: AccountNumbers,
    pub(crate) folder: PathBuf,
    pub(crate) accounts: AccountStates,
}

fn settled_states(mut states: AccountStates, lines: &[Line]) -> AccountStates {
    let lost: BTreeSet<Failure> = lines
        .iter()
        .filter(|line| line.source == Source::Account)
        .flat_map(|line| line.failures.iter().copied())
        .filter(|failure| [Failure::Storage, Failure::AccountMatch].contains(failure))
        .collect();
    if lost.is_empty() {
        return states;
    }
    for state in states.values_mut() {
        match state {
            AccountState::Fresh => *state = AccountState::Stale(lost.clone()),
            AccountState::Stale(found) => found.extend(lost.iter().copied()),
        }
    }
    states
}

#[derive(Debug)]
pub(crate) struct TossRun {
    pub(crate) exit: CollectExit,
    pub(crate) checked: Option<Checked>,
    pub(crate) entries: Vec<SourceEntry>,
}

impl From<CollectExit> for TossRun {
    fn from(exit: CollectExit) -> Self {
        Self {
            exit,
            checked: None,
            entries: Vec::new(),
        }
    }
}

const fn token_failure(error: TokenError) -> Failure {
    match error {
        TokenError::Rejected(_)
        | TokenError::RevokedRepeated
        | TokenError::MissingCredentials
        | TokenError::Http(TossHttpError::InvalidCredential) => Failure::Denied,
        TokenError::InvalidResponse | TokenError::Http(TossHttpError::ResponseTooLarge) => {
            Failure::Shape
        }
        TokenError::Http(TossHttpError::RateLimited) => Failure::Limited,
        TokenError::Store(_)
        | TokenError::Http(TossHttpError::InvalidEndpoint | TossHttpError::Configuration) => {
            Failure::Unavailable
        }
        TokenError::Http(TossHttpError::Transport)
        | TokenError::Renewal
        | TokenError::Superseded => Failure::Network,
    }
}

fn account_rows(body: &[u8], observed: Timestamp) -> Result<BrokerAccountRows, Failure> {
    let parsed: Value = serde_json::from_slice(body).map_err(|_error| Failure::Shape)?;
    if parsed.get("error").is_some_and(|error| !error.is_null()) {
        return Err(Failure::Shape);
    }
    let rows = parsed
        .get("result")
        .and_then(Value::as_array)
        .ok_or(Failure::Shape)?
        .iter()
        .map(|row| {
            let seq = row.get("accountSeq").and_then(Value::as_i64)?;
            let kind = row.get("accountType").and_then(Value::as_str)?;
            let number = row.get("accountNo").and_then(Value::as_str)?;
            BrokerAccountRow::from_broker_account_result(
                AccountId::new(seq),
                BrokerAccountTypeCode::new(kind),
                BrokerAccountNumberInput::new(number.to_owned()),
                observed,
            )
            .ok()
        })
        .collect::<Option<Vec<BrokerAccountRow>>>()
        .ok_or(Failure::Shape)?;
    BrokerAccountRows::try_new(rows).map_err(|_error| Failure::Shape)
}

async fn account_numbers(
    reader: &Reader,
    observed: Timestamp,
) -> Result<(AccountNumbers, BrokerAccountRows), Failure> {
    let response = reader
        .tokens()
        .get(&ReadRequest::new(ReadRoute::Accounts))
        .await
        .map_err(token_failure)?;
    if !(200..300).contains(&response.status()) {
        return Err(Failure::from(
            response
                .read_error(ReadEndpoint::Accounts, RetryDelay::Unknown)
                .port_error(),
        ));
    }
    let body = response.body().as_exposed_secret();
    let numbers = AccountNumbers::from_accounts_body(body).map_err(|_error| Failure::Shape)?;
    Ok((numbers, account_rows(body, observed)?))
}

fn rate_text<'body>(result: &'body Value, field: &str) -> Result<&'body str, Failure> {
    result
        .get(field)
        .and_then(Value::as_str)
        .ok_or(Failure::Shape)
}

fn rate_time(result: &Value, field: &str) -> Result<Timestamp, Failure> {
    TossTimestamp::try_from(rate_text(result, field)?)
        .map(TossTimestamp::into_domain)
        .map_err(|_error| Failure::Shape)
}

fn parsed_rate(body: &[u8], now: Timestamp) -> Result<FxRate, Failure> {
    let parsed: Value = serde_json::from_slice(body).map_err(|_error| Failure::Shape)?;
    let result = parsed.get("result").ok_or(Failure::Shape)?;
    if rate_text(result, "baseCurrency")? != "USD" || rate_text(result, "quoteCurrency")? != "KRW" {
        return Err(Failure::Shape);
    }
    let validity = TimeInterval::try_new(
        rate_time(result, "validFrom")?,
        rate_time(result, "validUntil")?,
    )
    .map_err(|_error| Failure::Shape)?;
    let mid =
        NumericInput::try_new(rate_text(result, "midRate")?).map_err(|_error| Failure::Shape)?;
    let rate = FxRate::parse(
        &mid,
        FxPair::UsdKrw,
        FxRateKind::Mid,
        validity,
        FxSource::TossOpenApi,
    )
    .map_err(|_error| Failure::Shape)?;
    let oldest = days(RATE_MAX_AGE_DAYS)
        .and_then(|span| now.checked_sub(span).ok())
        .ok_or(Failure::Unavailable)?;
    let latest = TimeSpan::try_new(
        SpanSeconds::new(RATE_LEAD_SECONDS),
        domain::Nanosecond::new(0),
    )
    .ok()
    .and_then(|span| now.checked_add(span).ok())
    .ok_or(Failure::Unavailable)?;
    if rate.as_of() < oldest || rate.as_of() > latest {
        return Err(Failure::NoRate);
    }
    Ok(rate)
}

async fn fx_rate(reader: &Reader, now: Timestamp) -> Result<FxRate, Failure> {
    let request = ReadRequest::new(ReadRoute::FxRate)
        .with_query(QueryKey::BaseCurrency, String::from("USD"))
        .with_query(QueryKey::QuoteCurrency, String::from("KRW"));
    let response = reader.tokens().get(&request).await.map_err(token_failure)?;
    if !(200..300).contains(&response.status()) {
        return Err(Failure::from(
            response
                .read_error(ReadEndpoint::FxRate, RetryDelay::Unknown)
                .port_error(),
        ));
    }
    parsed_rate(response.body().as_exposed_secret(), now)
}

async fn screened_gather(
    reader: &Reader,
    moment: &Moment,
    dir: &Path,
    screen: Screen,
) -> (Vec<Outcome>, AccountStates, Option<AccountNumbers>) {
    let found = match screen {
        Screen::Off => Ok((Listing::Ask, None)),
        Screen::Fetch => account_numbers(reader, moment.now)
            .await
            .map(|(numbers, rows)| (Listing::Known(rows), Some(numbers))),
    };
    match found {
        Ok((listing, numbers)) => {
            let book = LabelBook::open(dir).map_err(Failure::from);
            let recorded = match recorded_keys(dir, OutFile::Instrument) {
                Ok(keys) => Recorded::Known(keys),
                Err(StoreFailure) => Recorded::Unreadable,
            };
            let (outcomes, states) = gather(reader, moment, (book, listing, recorded)).await;
            (outcomes, states, numbers)
        }
        Err(failure) => (
            Source::ALL
                .map(|source| Outcome::failed(source, failure))
                .into_iter()
                .collect(),
            AccountStates::new(),
            None,
        ),
    }
}

pub(crate) fn toss_collect<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &TossOptions,
    (env, platform): (&E, &P),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    toss_stage(options, (env, platform), (out, err), Screen::Off).exit
}

pub(crate) fn toss_stage<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &TossOptions,
    (env, platform): (&E, &P),
    (out, err): (&mut Out, &mut Err),
    screen: Screen,
) -> TossRun {
    let store = EnvSecretStore::from_env(env);
    match keys_ready(&store) {
        SecretPresence::Present => {}
        SecretPresence::Absent => {
            return fail(err, &missing_keys_message(), CollectExit::TossKeysMissing).into();
        }
    }
    let prepared = match prepare(options, platform, err) {
        Ok(prepared) => prepared,
        Err(exit) => return exit.into(),
    };
    let _lock = match acquire(&prepared.lock_path, options.app_stopped) {
        Ok(lock) => lock,
        Err(refusal) => {
            return fail(err, &refusal.to_string(), CollectExit::TossLockUnavailable).into();
        }
    };
    let unavailable = "토스 수집을 실행할 환경을 준비하지 못했습니다. 토스에 요청하지 않았습니다.";
    let clock = LiveClock::new(Arc::clone(&prepared.runtime.clock), prepared.started);
    let Some(reader) = reader(&prepared, store, &clock) else {
        return fail(err, unavailable, CollectExit::RuntimeUnavailable).into();
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return fail(err, unavailable, CollectExit::RuntimeUnavailable).into();
    };
    let (Some(as_of), Some(date)) = (kst_instant(prepared.started), kst_date(prepared.started))
    else {
        return fail(err, unavailable, CollectExit::ClockUnavailable).into();
    };
    let moment = Moment {
        now: prepared.started,
        as_of,
        date,
    };
    let (outcomes, states, guard) =
        runtime.block_on(screened_gather(&reader, &moment, &prepared.out_dir, screen));
    let lines = store_outcomes(&prepared.out_dir, outcomes, guard.as_ref());
    for line in &lines {
        if writeln!(out, "{line}").is_err() {
            return fail(
                err,
                "표준 출력에 결과를 기록하지 못했습니다.",
                CollectExit::OutputFailed,
            )
            .into();
        }
    }
    TossRun {
        exit: verdict(&lines),
        entries: lines.iter().map(Line::entry).collect(),
        checked: guard.map(|found| Checked {
            guard: found,
            folder: prepared.out_dir,
            accounts: settled_states(states, &lines),
        }),
    }
}
