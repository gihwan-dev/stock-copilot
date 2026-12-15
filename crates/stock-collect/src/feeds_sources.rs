use std::collections::{BTreeMap, BTreeSet};
use std::sync::{PoisonError, RwLock, RwLockWriteGuard};

use application::{
    AiReadPolicy, CollectedEntry, CollectedObservation, DataAvailability, FeedCursor, FeedSource,
    InformationError, NewsFeed, NewsMetadata, PublicationTime, ResponseMismatch, Retention,
};
use domain::{
    CalendarDate, DartReceiptNo, Disclosure, DisclosureSource, NormalizedUrl, ReceiptNo,
    UntrustedText,
};
use sources::{
    DartDisclosureClient, DartDisclosurePage, HttpDataSource, KindFetchWindow, KindRejection,
    MAX_DART_PAGES, ParsedFeedItem, SourceFetch, SourceFetchOutcome, SourceHttpClient,
    SourcePayload, SourceRegistry, explain_kind_rss, http_error_to_information,
    http_status_to_error, parse_feed,
};

use crate::feeds_records::{Facts, FeedFailure, FeedNote, receipt_text};

const DART_TODAY_RSS_URL: &str = "https://dart.fss.or.kr/api/todayRSS.xml";

type Batch = DataAvailability<(Vec<CollectedObservation>, FeedCursor)>;

#[derive(Debug, Default)]
pub(crate) struct Ledger {
    pub(crate) facts: BTreeMap<String, Facts>,
    pub(crate) failures: BTreeSet<FeedFailure>,
    pub(crate) notes: BTreeMap<FeedNote, usize>,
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

#[derive(Debug)]
pub(crate) struct Watched<'a, F> {
    inner: &'a F,
    sidecar: &'a Sidecar,
}

impl<'a, F> Watched<'a, F> {
    pub(crate) const fn new(inner: &'a F, sidecar: &'a Sidecar) -> Self {
        Self { inner, sidecar }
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
        let result = self.inner.new_items(since).await;
        match &result {
            Ok(_) => {}
            Err(error) => self.sidecar.fail(FeedFailure::from(*error)),
        }
        result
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
        let url = KindFetchWindow::StartupCatchUp.feed_url();
        let Some(payload) = fetched(self.client, HttpDataSource::KindDisclosure, url).await? else {
            return Ok(DataAvailability::NoData);
        };
        let report = explain_kind_rss(payload.body());
        match report.rejected {
            KindRejection::Accepted => {}
            KindRejection::Rejected => return Err(schema()),
        }
        self.sidecar.note(FeedNote::Unreadable, report.skipped);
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

#[derive(Debug)]
pub(crate) struct DartApiFeed<'a> {
    pub(crate) dart: DartDisclosureClient,
    pub(crate) client: &'a SourceHttpClient,
    pub(crate) today: CalendarDate,
    pub(crate) sidecar: &'a Sidecar,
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

    fn cut_short(&self, error: Option<InformationError>) {
        self.sidecar.fail(FeedFailure::Partial);
        if let Some(found) = error {
            self.sidecar.fail(FeedFailure::from(found));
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
        let mut page_no = 1_u32;
        loop {
            let first = page_no <= 1;
            let page = match (
                self.dart.fetch_page(self.today, self.today, page_no).await,
                first,
            ) {
                (Ok(DataAvailability::Available(page)), _) => page,
                (Ok(DataAvailability::NoData), _) => break,
                (Ok(DataAvailability::NotConfigured), true) => {
                    return Ok(DataAvailability::NotConfigured);
                }
                (Err(error), true) => return Err(error),
                (Ok(DataAvailability::NotConfigured), false) => {
                    self.cut_short(None);
                    break;
                }
                (Err(error), false) => {
                    self.cut_short(Some(error));
                    break;
                }
            };
            self.take(&page, &mut observations);
            if page_no >= page.total_page() {
                break;
            }
            if page_no >= MAX_DART_PAGES {
                let left = page.total_page().saturating_sub(page_no);
                let count = match usize::try_from(left) {
                    Ok(found) => found,
                    Err(_error) => usize::MAX,
                };
                self.sidecar.note(FeedNote::PagesLeft, count);
                break;
            }
            page_no = page_no.saturating_add(1);
        }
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
