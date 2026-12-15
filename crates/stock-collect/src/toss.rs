use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use application::{
    BrokerRead, EventBus, MarketInfo, PortError, PortErrorKind, SecretKey, TransactionRead,
    UnavailableCause,
};
use broker_toss::{RequestWait, TokenManager, TossAccountRead, TossEndpoint, TossHttpClient};
use domain::{
    AccountId, BrokerAccountKind, Currency, Holding, KnownMarket, MasterInstrumentFacts,
    QuoteInstrument, SavedQuoteInstrument, SettlementWindow, SpanSeconds, Symbol, TimeInterval,
    TimeSpan, Timestamp, TransactionFilter, TransactionKind,
};
use serde_json::Value;

use crate::cli::TossOptions;
use crate::env::{CollectEnvVar, EnvSource};
use crate::exit::CollectExit;
use crate::notion::{CollectPlatform, WallClock};
use crate::secret_store::EnvSecretStore;
use crate::toss_lock::acquire;
use crate::toss_records::{
    AccountFacts, HeldInstrument, Occurrences, OutFile, accepted, account_record, calendar_records,
    current_record, held, holding_line, instrument_record, kst, kst_date, kst_instant,
    price_record, snapshot_record, trade_record,
};
use crate::toss_store::{Completeness, Counts, Store, prepare_dir};
use crate::toss_support::{
    CollectAuthority, CollectIssuer, LiveClock, QuietRenewal, collect_instrument_id, market_word,
};
use crate::write_line;

const TRANSACTION_DAYS: u64 = 90;
const SETTLEMENT_LEAD_DAYS: u64 = 7;
const CANDLE_DAYS: u64 = 30;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        })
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

#[derive(Debug)]
struct Outcome {
    source: Source,
    files: BTreeMap<OutFile, Vec<Value>>,
    skipped: usize,
    failure: Option<Failure>,
}

impl Outcome {
    fn new(source: Source) -> Self {
        Self {
            source,
            files: BTreeMap::new(),
            skipped: 0,
            failure: None,
        }
    }

    fn fail(&mut self, failure: Failure) {
        if self.failure.is_none() {
            self.failure = Some(failure);
        }
    }

    fn skip(&mut self) {
        self.skipped = self.skipped.saturating_add(1);
    }

    fn keep(&mut self, file: OutFile, record: Option<Value>) {
        if let Some(value) = record.filter(|value| accepted(file, value)) {
            self.files.entry(file).or_default().push(value);
        } else {
            self.skip();
            self.fail(Failure::Rejected);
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

async fn accounts(reader: &Reader) -> Result<Vec<Labelled>, Failure> {
    let rows = reader.accounts().await.map_err(Failure::from)?;
    let mut ids: Vec<AccountId> = rows
        .rows()
        .iter()
        .filter(|row| *row.kind() == BrokerAccountKind::Brokerage)
        .map(|row| row.account().clone())
        .collect();
    ids.sort_by_key(AccountId::as_i64);
    Ok(ids
        .into_iter()
        .enumerate()
        .map(|(index, id)| Labelled {
            label: format!("계좌 {}", index.saturating_add(1)),
            id,
        })
        .collect())
}

struct HoldingsPass {
    holdings: Outcome,
    account: Outcome,
    instruments: BTreeMap<(&'static str, String), HeldInstrument>,
}

impl HoldingsPass {
    fn take(&mut self, holding: &Holding, label: &str, moment: &Moment) -> Option<Value> {
        let line = holding_line(holding);
        let snapshot = line
            .clone()
            .map(|value| snapshot_record(&moment.date, label, &value));
        let valid = snapshot
            .as_ref()
            .is_some_and(|value| accepted(OutFile::HoldingSnapshot, value));
        self.holdings.keep(OutFile::HoldingSnapshot, snapshot);
        let kept = line.filter(|_value| valid)?;
        if let Some(instrument) = held(holding) {
            let _previous = self
                .instruments
                .insert((instrument.market, instrument.symbol.clone()), instrument);
        }
        Some(kept)
    }
}

const fn cash_word(currency: Currency) -> &'static str {
    match currency {
        Currency::Krw => "krw",
        Currency::Usd => "usd",
    }
}

async fn cash(reader: &Reader, id: &AccountId, facts: &mut AccountFacts) -> Option<Failure> {
    let mut failure = None;
    for currency in [Currency::Krw, Currency::Usd] {
        match reader.buying_power(id, currency).await {
            Ok(power) => {
                if let Ok(amount) = power.money() {
                    let _previous = facts.cash.insert(cash_word(currency), amount);
                }
            }
            Err(error) => failure = failure.or_else(|| Some(Failure::from(error))),
        }
    }
    failure
}

async fn holdings(reader: &Reader, list: &[Labelled], moment: &Moment) -> HoldingsPass {
    let mut pass = HoldingsPass {
        holdings: Outcome::new(Source::Holdings),
        account: Outcome::new(Source::Account),
        instruments: BTreeMap::new(),
    };
    for entry in list {
        let mut facts = AccountFacts::default();
        match reader.holdings(&entry.id).await {
            Ok(observation) => {
                facts.reported = Some(*observation.reported());
                let lines: Vec<Value> = observation
                    .holdings()
                    .iter()
                    .filter_map(|holding| pass.take(holding, &entry.label, moment))
                    .collect();
                pass.holdings.keep(
                    OutFile::CurrentHoldings,
                    Some(current_record(&moment.as_of, &entry.label, &lines)),
                );
            }
            Err(error) => {
                pass.holdings.fail(error.into());
                pass.account.fail(error.into());
            }
        }
        if let Some(failure) = cash(reader, &entry.id, &mut facts).await {
            pass.account.fail(failure);
        }
        pass.account.keep(
            OutFile::Account,
            Some(account_record(&moment.as_of, &entry.label, &facts)),
        );
    }
    pass
}

async fn transactions(reader: &Reader, list: &[Labelled], moment: &Moment) -> Outcome {
    let mut outcome = Outcome::new(Source::Transactions);
    let period = days(TRANSACTION_DAYS)
        .zip(days(SETTLEMENT_LEAD_DAYS))
        .and_then(|(back, ahead)| {
            let from = moment
                .now
                .checked_sub(back)
                .ok()?
                .date_at_offset(kst())
                .ok()?;
            let to = moment
                .now
                .checked_add(ahead)
                .ok()?
                .date_at_offset(kst())
                .ok()?;
            SettlementWindow::try_new(from, to).ok()
        });
    let kinds = TransactionFilter::only(vec![TransactionKind::Buy, TransactionKind::Sell]).ok();
    let (Some(window), Some(filter)) = (period, kinds) else {
        outcome.fail(Failure::Unavailable);
        return outcome;
    };
    for entry in list {
        let rows = match reader.transactions(&entry.id, window, &filter).await {
            Ok(TransactionRead::Complete(observation)) => {
                observation.rows().observed_rows().to_vec()
            }
            Ok(TransactionRead::Incomplete(partial)) => {
                outcome.fail(Failure::Partial);
                partial
                    .received
                    .iter()
                    .flat_map(|batch| batch.observed_rows().iter().cloned())
                    .collect()
            }
            Err(error) => {
                outcome.fail(error.into());
                Vec::new()
            }
        };
        let mut seen = Occurrences::default();
        for row in &rows {
            match trade_record(&entry.label, row, &mut seen) {
                Some(value) => outcome.keep(OutFile::Transaction, Some(value)),
                None => outcome.skip(),
            }
        }
    }
    outcome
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
            outcome.skip();
            continue;
        };
        match reader.history_daily_candles(&quote, window).await {
            Ok(candles) => {
                for candle in &candles {
                    match price_record(instrument, candle) {
                        Some(value) => outcome.keep(OutFile::DailyPrice, Some(value)),
                        None => outcome.skip(),
                    }
                }
            }
            Err(error) => outcome.fail(error.into()),
        }
    }
    outcome
}

async fn instruments(reader: &Reader) -> Outcome {
    let mut outcome = Outcome::new(Source::Instruments);
    for market in [KnownMarket::Kr, KnownMarket::Us] {
        match reader
            .instrument_master(&CollectAuthority, &CollectIssuer, market)
            .await
        {
            Ok(master) => {
                for entry in master.entries() {
                    match instrument_record(market_word(market), entry) {
                        Some(value) => outcome.keep(OutFile::Instrument, Some(value)),
                        None => outcome.skip(),
                    }
                }
            }
            Err(error) => outcome.fail(error.into()),
        }
    }
    outcome
}

async fn calendars(reader: &Reader) -> Outcome {
    let mut outcome = Outcome::new(Source::Calendar);
    for market in [KnownMarket::Kr, KnownMarket::Us] {
        match reader.calendar(market).await {
            Ok(calendar) => {
                for record in calendar_records(market_word(market), &calendar) {
                    outcome.keep(OutFile::MarketCalendar, record);
                }
            }
            Err(error) => outcome.fail(error.into()),
        }
    }
    outcome
}

async fn gather(reader: &Reader, moment: &Moment) -> Vec<Outcome> {
    let mut outcomes = Vec::new();
    match accounts(reader).await {
        Ok(list) => {
            let pass = holdings(reader, &list, moment).await;
            let mut prices = daily_prices(reader, &pass.instruments, moment).await;
            if pass
                .holdings
                .failure
                .is_some_and(|failure| failure != Failure::Rejected)
            {
                prices.fail(Failure::Upstream);
            }
            outcomes.push(pass.holdings);
            outcomes.push(pass.account);
            outcomes.push(transactions(reader, &list, moment).await);
            outcomes.push(prices);
        }
        Err(failure) => {
            for source in [Source::Holdings, Source::Account, Source::Transactions] {
                let mut outcome = Outcome::new(source);
                outcome.fail(failure);
                outcomes.push(outcome);
            }
            let mut prices = Outcome::new(Source::DailyPrices);
            prices.fail(Failure::Upstream);
            outcomes.push(prices);
        }
    }
    outcomes.push(instruments(reader).await);
    outcomes.push(calendars(reader).await);
    outcomes
}

fn fail<Err: Write>(err: &mut Err, message: &str, exit: CollectExit) -> CollectExit {
    write_line(err, message);
    exit
}

fn keys_ready(store: &EnvSecretStore) -> bool {
    [SecretKey::TossClientId, SecretKey::TossClientSecret]
        .into_iter()
        .all(|key| store.holds(key))
}

fn missing_keys_message() -> String {
    let names = [CollectEnvVar::TossClientId, CollectEnvVar::TossClientSecret]
        .map(|variable| format!("{variable}({})", variable.keychain_name()))
        .join(", ");
    format!(
        "토스 연결 키 {names}가 없거나 비어 있습니다. `secret run <키체인 이름>=<환경 변수> -- stock-collect toss`로 넘기세요. 토스에 요청하지 않았습니다."
    )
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
    failure: Option<Failure>,
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let failure = self
            .failure
            .map_or_else(|| "없음".to_owned(), |found| found.to_string());
        write!(
            f,
            "{}: 새 항목 {}, 건너뜀 {}, 실패 {failure}",
            self.source.label(),
            self.counts.added,
            self.counts.present.saturating_add(self.skipped)
        )
    }
}

fn store_outcomes(dir: &Path, outcomes: Vec<Outcome>) -> Vec<Line> {
    let mut store = Store::open(dir);
    let mut lines = Vec::new();
    for mut outcome in outcomes {
        let completeness = if outcome.failure.is_some() {
            Completeness::Partial
        } else {
            Completeness::Whole
        };
        let mut counted = Counts::default();
        let files: Vec<OutFile> = OutFile::ALL
            .into_iter()
            .filter(|file| outcome.files.contains_key(file) || *file == outcome.source.counted())
            .collect();
        for file in files {
            let records = match outcome.files.remove(&file) {
                Some(found) => found,
                None if completeness == Completeness::Partial => continue,
                None => Vec::new(),
            };
            match store.save(file, &records, completeness) {
                Ok(counts) if file == outcome.source.counted() => counted = counts,
                Ok(_) => {}
                Err(_) => outcome.fail(Failure::Storage),
            }
        }
        lines.push(Line {
            source: outcome.source,
            counts: counted,
            skipped: outcome.skipped,
            failure: outcome.failure,
        });
    }
    if store.commit().is_err() {
        for line in &mut lines {
            line.failure = line.failure.or(Some(Failure::Storage));
        }
    }
    lines
}

fn verdict(lines: &[Line]) -> CollectExit {
    let failed = lines.iter().filter(|line| line.failure.is_some()).count();
    if failed == 0 {
        CollectExit::Success
    } else if failed == lines.len() {
        CollectExit::TossFailed
    } else {
        CollectExit::LoadPartiallyFailed
    }
}

pub(crate) fn toss_collect<E: EnvSource, P: CollectPlatform, Out: Write, Err: Write>(
    options: &TossOptions,
    (env, platform): (&E, &P),
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    let store = EnvSecretStore::from_env(env);
    if !keys_ready(&store) {
        return fail(err, &missing_keys_message(), CollectExit::TossKeysMissing);
    }
    let prepared = match prepare(options, platform, err) {
        Ok(prepared) => prepared,
        Err(exit) => return exit,
    };
    let _lock = match acquire(&prepared.lock_path) {
        Ok(lock) => lock,
        Err(refusal) => {
            return fail(err, &refusal.to_string(), CollectExit::TossLockUnavailable);
        }
    };
    let unavailable = "토스 수집을 실행할 환경을 준비하지 못했습니다. 토스에 요청하지 않았습니다.";
    let clock = LiveClock::new(Arc::clone(&prepared.runtime.clock), prepared.started);
    let Some(reader) = reader(&prepared, store, &clock) else {
        return fail(err, unavailable, CollectExit::RuntimeUnavailable);
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return fail(err, unavailable, CollectExit::RuntimeUnavailable);
    };
    let (Some(as_of), Some(date)) = (kst_instant(prepared.started), kst_date(prepared.started))
    else {
        return fail(err, unavailable, CollectExit::ClockUnavailable);
    };
    let moment = Moment {
        now: prepared.started,
        as_of,
        date,
    };
    let outcomes = runtime.block_on(gather(&reader, &moment));
    let lines = store_outcomes(&prepared.out_dir, outcomes);
    for line in &lines {
        if writeln!(out, "{line}").is_err() {
            return fail(
                err,
                "표준 출력에 결과를 기록하지 못했습니다.",
                CollectExit::OutputFailed,
            );
        }
    }
    verdict(&lines)
}
