use std::collections::{BTreeMap, BTreeSet};
use std::sync::{PoisonError, RwLock, RwLockWriteGuard};

use application::{
    AiReadPolicy, CollectedEntry, CollectedObservation, DataAvailability, FeedCursor, FeedSource,
    InformationError, NewsFeed, NewsMetadata, PublicationTime, ResetTime, ResponseMismatch,
    Retention,
};
use domain::{
    CalendarDate, DartReceiptNo, Disclosure, DisclosureSource, NormalizedUrl, ReceiptNo, Timestamp,
    UntrustedText,
};
use sources::{
    DartDisclosureClient, DartDisclosurePage, HttpDataSource, KindDisclosureEntry, KindFetchWindow,
    KindRejection, ParsedFeedItem, SourceFetch, SourceFetchOutcome, SourceHttpClient,
    SourcePayload, SourceRegistry, explain_kind_rss, http_error_to_information,
    http_status_to_error, parse_feed,
};

use crate::feeds_budget::Allowance;
use crate::feeds_progress::{PageMark, Progress};
use crate::feeds_records::{Cap, Facts, FeedFailure, FeedNote, receipt_text};

const DART_TODAY_RSS_URL: &str = "https://dart.fss.or.kr/api/todayRSS.xml";

type Batch = DataAvailability<(Vec<CollectedObservation>, FeedCursor)>;

#[derive(Debug, Default)]
pub(crate) struct Ledger {
    pub(crate) facts: BTreeMap<String, Facts>,
    pub(crate) failures: BTreeSet<FeedFailure>,
    pub(crate) notes: BTreeMap<FeedNote, usize>,
    pub(crate) error: Option<InformationError>,
    pub(crate) pages: BTreeMap<CalendarDate, PageMark>,
    pub(crate) cap: Cap,
}

#[derive(Debug, Default)]
pub(crate) struct Sidecar(RwLock<Ledger>);

impl Sidecar {
    fn ledger(&self) -> RwLockWriteGuard<'_, Ledger> {
        match self.0.write() {
            Ok(guard) => guard,
            Err(poisoned) => PoisonError::into_inner(poisoned),
        }
    }

    pub(crate) fn fail(&self, failure: FeedFailure) {
        let _fresh = self.ledger().failures.insert(failure);
    }

    pub(crate) fn fault(&self, error: InformationError) {
        let mut ledger = self.ledger();
        let _fresh = ledger.failures.insert(FeedFailure::from(error));
        ledger.error = Some(ledger.error.unwrap_or(error));
    }

    fn reach(&self, later: BTreeSet<String>) {
        self.ledger().cap = Cap::Reached(later);
    }

    fn mark(&self, day: CalendarDate, mark: PageMark) {
        let _previous = self.ledger().pages.insert(day, mark);
    }

    pub(crate) fn note(&self, note: FeedNote, count: usize) {
        if count > 0 {
            let mut ledger = self.ledger();
            let total = ledger.notes.entry(note).or_insert(0);
            *total = total.saturating_add(count);
        }
    }

    fn remember(&self, disclosure: &Disclosure, facts: Facts) {
        let _previous = self
            .ledger()
            .facts
            .insert(receipt_text(disclosure).to_owned(), facts);
    }

    pub(crate) fn into_ledger(self) -> Ledger {
        match self.0.into_inner() {
            Ok(ledger) => ledger,
            Err(poisoned) => PoisonError::into_inner(poisoned),
        }
    }
}

pub(crate) const fn cut_off() -> InformationError {
    InformationError::Unavailable(ResetTime::NotProvided)
}

pub(crate) struct Watched<'a, F> {
    inner: &'a F,
    sidecar: &'a Sidecar,
    allowance: &'a Allowance,
}

impl<'a, F> Watched<'a, F> {
    pub(crate) const fn new(inner: &'a F, sidecar: &'a Sidecar, allowance: &'a Allowance) -> Self {
        Self {
            inner,
            sidecar,
            allowance,
        }
    }
}

impl<F: NewsFeed> NewsFeed for Watched<'_, F> {
    fn source(&self) -> FeedSource {
        self.inner.source()
    }

    fn metadata(&self) -> NewsMetadata {
        self.inner.metadata()
    }

    async fn new_items(&self, since: FeedCursor) -> Result<Batch, InformationError> {
        match self.allowance.within(self.inner.new_items(since)).await {
            Some(Ok(batch)) => Ok(batch),
            Some(Err(error)) => {
                self.sidecar.fault(error);
                Err(error)
            }
            None => {
                self.sidecar.fail(FeedFailure::RateLimited);
                Err(cut_off())
            }
        }
    }
}

fn metadata(source: HttpDataSource) -> NewsMetadata {
    let spec = SourceRegistry::spec(source);
    NewsMetadata::new(
        Retention::NotStored,
        AiReadPolicy::TitleOnly,
        spec.conditional_get(),
        spec.user_agent(),
    )
}

const fn schema() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Schema)
}

fn available(observations: Vec<CollectedObservation>, since: FeedCursor) -> Batch {
    if observations.is_empty() {
        DataAvailability::NoData
    } else {
        DataAvailability::Available((observations, since))
    }
}

pub(crate) async fn fetched(
    client: &SourceHttpClient,
    source: HttpDataSource,
    url: &str,
) -> Result<Option<SourcePayload>, InformationError> {
    let outcome = client
        .fetch(&SourceFetch::new(source, url))
        .await
        .map_err(|error| http_error_to_information(source, error))?;
    match outcome {
        SourceFetchOutcome::Modified(payload) => Ok(Some(payload)),
        SourceFetchOutcome::NotModified => Ok(None),
        SourceFetchOutcome::HttpFailure { status, .. } => Err(http_status_to_error(source, status)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    NewestFirst,
    Mixed,
}

fn order(times: impl Iterator<Item = PublicationTime>) -> Order {
    let known: Vec<Timestamp> = times
        .filter_map(|time| match time {
            PublicationTime::Known(at) => Some(at),
            PublicationTime::NotProvided => None,
        })
        .collect();
    if known
        .iter()
        .zip(known.iter().skip(1))
        .all(|(earlier, later)| earlier >= later)
    {
        Order::NewestFirst
    } else {
        Order::Mixed
    }
}

fn later_than_tail(entries: &[KindDisclosureEntry]) -> BTreeSet<String> {
    let timed: Vec<(&KindDisclosureEntry, Timestamp)> = entries
        .iter()
        .filter_map(|entry| match entry.published_at() {
            PublicationTime::Known(at) => Some((entry, at)),
            PublicationTime::NotProvided => None,
        })
        .collect();
    let Some(tail) = timed.iter().map(|(_entry, at)| *at).min() else {
        return BTreeSet::new();
    };
    timed
        .into_iter()
        .filter(|(_entry, at)| *at > tail)
        .map(|(entry, _at)| receipt_text(entry.disclosure()).to_owned())
        .collect()
}

#[derive(Debug)]
pub(crate) struct KindFeed<'a> {
    pub(crate) client: &'a SourceHttpClient,
    pub(crate) sidecar: &'a Sidecar,
}

impl NewsFeed for KindFeed<'_> {
    fn source(&self) -> FeedSource {
        FeedSource::Disclosure(DisclosureSource::Kind)
    }

    fn metadata(&self) -> NewsMetadata {
        metadata(HttpDataSource::KindDisclosure)
    }

    async fn new_items(&self, since: FeedCursor) -> Result<Batch, InformationError> {
        let window = KindFetchWindow::StartupCatchUp;
        let url = window.feed_url();
        let Some(payload) = fetched(self.client, HttpDataSource::KindDisclosure, url).await? else {
            return Ok(DataAvailability::NoData);
        };
        let report = explain_kind_rss(payload.body());
        match report.rejected {
            KindRejection::Accepted => {}
            KindRejection::Rejected => return Err(schema()),
        }
        self.sidecar.note(FeedNote::Unreadable, report.skipped);
        if report.entries.len().saturating_add(report.skipped) >= usize::from(window.page_size()) {
            match order(report.entries.iter().map(KindDisclosureEntry::published_at)) {
                Order::NewestFirst => self.sidecar.reach(later_than_tail(&report.entries)),
                Order::Mixed => self.sidecar.fail(FeedFailure::CapReached),
            }
        }
        let now = self.client.now();
        let mut observations = Vec::new();
        for entry in &report.entries {
            let disclosure = entry.disclosure().clone();
            self.sidecar.remember(
                &disclosure,
                Facts {
                    company: Some(entry.corp_name().as_untrusted_str().to_owned()),
                    symbol: None,
                    day: None,
                },
            );
            observations.push(CollectedObservation::new(
                CollectedEntry::Disclosure(disclosure),
                entry.published_at(),
                now,
            ));
        }
        Ok(available(observations, since))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DayEnd {
    Answered,
    Short,
    Failed(InformationError),
    Cut,
    Unconfigured,
}

pub(crate) struct DartApiFeed<'a> {
    pub(crate) dart: DartDisclosureClient,
    pub(crate) client: &'a SourceHttpClient,
    pub(crate) days: Vec<CalendarDate>,
    pub(crate) progress: &'a Progress,
    pub(crate) sidecar: &'a Sidecar,
    pub(crate) allowance: &'a Allowance,
}

impl DartApiFeed<'_> {
    fn take(&self, page: &DartDisclosurePage, observations: &mut Vec<CollectedObservation>) {
        let now = self.client.now();
        for entry in page.entries() {
            let disclosure = entry.disclosure().clone();
            self.sidecar.remember(
                &disclosure,
                Facts {
                    company: Some(entry.corp_name().as_untrusted_str().to_owned()),
                    symbol: entry.stock_code().map(|code| code.as_str().to_owned()),
                    day: Some(entry.receipt_date()),
                },
            );
            observations.push(CollectedObservation::new(
                CollectedEntry::Disclosure(disclosure),
                PublicationTime::NotProvided,
                now,
            ));
        }
    }

    async fn day(&self, day: CalendarDate, observations: &mut Vec<CollectedObservation>) -> DayEnd {
        let mut last = None;
        let end = self.walk(day, observations, &mut last).await;
        match (end, last) {
            (DayEnd::Answered, _) => self.sidecar.mark(day, PageMark::Done),
            (_, Some(page)) => self.sidecar.mark(day, PageMark::Upto(page)),
            (_, None) => {}
        }
        end
    }

    async fn walk(
        &self,
        day: CalendarDate,
        observations: &mut Vec<CollectedObservation>,
        last: &mut Option<u32>,
    ) -> DayEnd {
        let start = self.progress.first_page(day);
        let mut page_no = start;
        loop {
            let Some(answer) = self
                .allowance
                .within(self.dart.fetch_page(day, day, page_no))
                .await
            else {
                return DayEnd::Cut;
            };
            let page = match (answer, page_no <= start) {
                (Ok(DataAvailability::Available(page)), _) => page,
                (Ok(DataAvailability::NoData), true) => return DayEnd::Answered,
                (Ok(DataAvailability::NoData), false) => return DayEnd::Short,
                (Ok(DataAvailability::NotConfigured), _) => return DayEnd::Unconfigured,
                (Err(error), true) => return DayEnd::Failed(error),
                (Err(error), false) => {
                    self.sidecar.fault(error);
                    return DayEnd::Short;
                }
            };
            self.take(&page, observations);
            *last = Some(page_no);
            if page_no >= page.total_page() {
                return DayEnd::Answered;
            }
            page_no = page_no.saturating_add(1);
        }
    }

    async fn every_day(&self, observations: &mut Vec<CollectedObservation>) {
        let mut trouble = DayEnd::Answered;
        let mut answered = 0_usize;
        for day in &self.days {
            match self.day(*day, observations).await {
                DayEnd::Answered => answered = answered.saturating_add(1),
                DayEnd::Short => self.sidecar.fail(FeedFailure::Partial),
                DayEnd::Failed(error @ InformationError::InvalidCredential(_)) => {
                    self.sidecar.fault(error);
                    trouble = DayEnd::Failed(error);
                    break;
                }
                DayEnd::Failed(error) => {
                    self.sidecar.fault(error);
                    trouble = DayEnd::Failed(error);
                }
                DayEnd::Cut => {
                    self.sidecar.fail(FeedFailure::RateLimited);
                    trouble = DayEnd::Cut;
                    break;
                }
                DayEnd::Unconfigured => {
                    self.sidecar.fail(FeedFailure::Internal);
                    trouble = DayEnd::Unconfigured;
                    break;
                }
            }
        }
        match trouble {
            DayEnd::Failed(_) | DayEnd::Cut | DayEnd::Unconfigured
                if answered > 0 || !observations.is_empty() =>
            {
                self.sidecar.fail(FeedFailure::Partial);
            }
            DayEnd::Answered
            | DayEnd::Short
            | DayEnd::Failed(_)
            | DayEnd::Cut
            | DayEnd::Unconfigured => {}
        }
    }
}

impl NewsFeed for DartApiFeed<'_> {
    fn source(&self) -> FeedSource {
        FeedSource::Disclosure(DisclosureSource::Dart)
    }

    fn metadata(&self) -> NewsMetadata {
        metadata(HttpDataSource::DartDisclosureApi)
    }

    async fn new_items(&self, since: FeedCursor) -> Result<Batch, InformationError> {
        let mut observations = Vec::new();
        self.every_day(&mut observations).await;
        Ok(available(observations, since))
    }
}

fn receipt_param(link: &str) -> Option<&str> {
    let (_address, rest) = link.split_once('?')?;
    let query = rest.split_once('#').map_or(rest, |(before, _after)| before);
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        key.eq_ignore_ascii_case("rcpNo").then(|| value.trim())
    })
}

fn company_of(title: &str) -> Option<String> {
    let trimmed = title.trim_start();
    let rest = match trimmed.strip_prefix('(') {
        Some(after) => after.split_once(')')?.1,
        None => trimmed,
    };
    let (company, _report) = rest.split_once(" - ")?;
    let name = company.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn rss_disclosure(item: &ParsedFeedItem) -> Option<Disclosure> {
    if item.title.is_empty() || item.link.is_empty() {
        return None;
    }
    let receipt = DartReceiptNo::try_new(receipt_param(&item.link)?).ok()?;
    let url = NormalizedUrl::try_new(&item.link).ok()?;
    let title = UntrustedText::try_new(&item.title).ok()?;
    Some(Disclosure::new(ReceiptNo::Dart(receipt), url, title, None))
}

#[derive(Debug)]
pub(crate) struct DartRssFeed<'a> {
    pub(crate) client: &'a SourceHttpClient,
    pub(crate) sidecar: &'a Sidecar,
}

impl NewsFeed for DartRssFeed<'_> {
    fn source(&self) -> FeedSource {
        FeedSource::Disclosure(DisclosureSource::Dart)
    }

    fn metadata(&self) -> NewsMetadata {
        metadata(HttpDataSource::DartDisclosureRss)
    }

    async fn new_items(&self, since: FeedCursor) -> Result<Batch, InformationError> {
        let source = HttpDataSource::DartDisclosureRss;
        let Some(payload) = fetched(self.client, source, DART_TODAY_RSS_URL).await? else {
            return Ok(DataAvailability::NoData);
        };
        let items = parse_feed(payload.body())?;
        let now = self.client.now();
        let mut observations = Vec::new();
        let mut unreadable = 0_usize;
        for item in &items {
            match rss_disclosure(item) {
                Some(disclosure) => {
                    self.sidecar.remember(
                        &disclosure,
                        Facts {
                            company: company_of(&item.title),
                            symbol: None,
                            day: None,
                        },
                    );
                    observations.push(CollectedObservation::new(
                        CollectedEntry::Disclosure(disclosure),
                        item.published_at,
                        now,
                    ));
                }
                None => unreadable = unreadable.saturating_add(1),
            }
        }
        self.sidecar.note(FeedNote::Unreadable, unreadable);
        if !items.is_empty() && observations.is_empty() {
            return Err(schema());
        }
        Ok(available(observations, since))
    }
}
