use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use application::{
    CollectedEntry, FeedSource, InformationError, MacroObservation, MacroUnit, PublicationTime,
    feed_data_source,
};
use domain::{
    CalendarDate, DataSource, Disclosure, DisclosureSource, InformationSource, NewsItem, ReceiptNo,
};
use serde_json::{Value, json};

use crate::env::CollectEnvVar;
use crate::feeds_store::Arrival;
use crate::toss_records::{Acceptance, OutFile, accepted, date_text, kst_instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FeedFailure {
    Unavailable,
    Shape,
    Denied,
    NotConfigured,
    Partial,
    Rejected,
    Storage,
}

impl fmt::Display for FeedFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unavailable => "연결 실패",
            Self::Shape => "응답 형식",
            Self::Denied => "인증 거부",
            Self::NotConfigured => "설정 없음",
            Self::Partial => "일부만 받음",
            Self::Rejected => "레코드 거부",
            Self::Storage => "저장 실패",
        })
    }
}

impl From<InformationError> for FeedFailure {
    fn from(error: InformationError) -> Self {
        match error {
            InformationError::Unavailable(_) => Self::Unavailable,
            InformationError::InvalidResponse(_) => Self::Shape,
            InformationError::InvalidCredential(_) => Self::Denied,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FeedNote {
    MissingTime,
    MissingCompany,
    Unreadable,
    PagesLeft,
    Repaired,
}

impl FeedNote {
    const fn label(self) -> &'static str {
        match self {
            Self::MissingTime => "시각 없음",
            Self::MissingCompany => "회사명 없음",
            Self::Unreadable => "읽지 못한 항목",
            Self::PagesLeft => "남은 쪽",
            Self::Repaired => "손상 복구",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Idle {
    MissingKey(CollectEnvVar),
    ReplacedByApi,
}

impl fmt::Display for Idle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingKey(variable) => write!(f, "수집 안 함 키 없음({variable})"),
            Self::ReplacedByApi => f.write_str("수집 안 함 DART API로 대신함"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) company: Option<String>,
    pub(crate) symbol: Option<String>,
    pub(crate) day: Option<CalendarDate>,
}

#[derive(Debug)]
pub(crate) struct Row {
    pub(crate) source: DataSource,
    pub(crate) file: OutFile,
    pub(crate) records: Vec<Value>,
    pub(crate) skipped: usize,
    pub(crate) failures: BTreeSet<FeedFailure>,
    pub(crate) notes: BTreeMap<FeedNote, usize>,
    pub(crate) idle: Option<Idle>,
}

impl Row {
    pub(crate) const fn new(source: DataSource, file: OutFile) -> Self {
        Self {
            source,
            file,
            records: Vec::new(),
            skipped: 0,
            failures: BTreeSet::new(),
            notes: BTreeMap::new(),
            idle: None,
        }
    }

    pub(crate) const fn idle(source: DataSource, file: OutFile, idle: Idle) -> Self {
        let mut row = Self::new(source, file);
        row.idle = Some(idle);
        row
    }

    pub(crate) fn fail(&mut self, failure: FeedFailure) {
        let _fresh = self.failures.insert(failure);
    }

    pub(crate) fn note(&mut self, note: FeedNote, count: usize) {
        if count > 0 {
            let total = self.notes.entry(note).or_insert(0);
            *total = total.saturating_add(count);
        }
    }

    fn skip(&mut self) {
        self.skipped = self.skipped.saturating_add(1);
    }

    pub(crate) fn offer(&mut self, record: Result<Value, FeedNote>) {
        match record.map(|value| (accepted(self.file, &value), value)) {
            Ok((Acceptance::Accepted, value)) => self.records.push(value),
            Ok((Acceptance::Refused, _value)) => {
                self.skip();
                self.fail(FeedFailure::Rejected);
            }
            Err(note) => {
                self.skip();
                self.note(note, 1);
            }
        }
    }

    pub(crate) fn take_arrivals(
        &mut self,
        arrivals: Vec<Arrival>,
        facts: &BTreeMap<String, Facts>,
    ) {
        for arrival in arrivals {
            let record = match (&arrival.entry, self.file) {
                (CollectedEntry::Disclosure(item), OutFile::Disclosure) => {
                    disclosure_record(item, arrival.published, facts.get(receipt_text(item)))
                }
                (CollectedEntry::News(item), OutFile::News) => news_record(item, arrival.published),
                (CollectedEntry::Disclosure(_) | CollectedEntry::News(_), _) => Ok(Value::Null),
            };
            self.offer(record);
        }
    }
}

#[derive(Debug)]
pub(crate) struct Line<'row> {
    pub(crate) row: &'row Row,
    pub(crate) added: usize,
    pub(crate) present: usize,
}

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: 새 항목 {}, 건너뜀 {}",
            source_name(self.row.source),
            self.added,
            self.present.saturating_add(self.row.skipped)
        )?;
        for (note, count) in &self.row.notes {
            write!(f, ", {} {count}", note.label())?;
        }
        if self.row.failures.is_empty() {
            f.write_str(", 실패 없음")?;
        } else {
            let names = self
                .row
                .failures
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<String>>()
                .join("·");
            write!(f, ", 실패 {names}")?;
        }
        match self.row.idle {
            Some(idle) => write!(f, ", {idle}"),
            None => Ok(()),
        }
    }
}

#[must_use]
pub const fn source_name(source: DataSource) -> &'static str {
    match source {
        DataSource::KindDisclosure => "KindDisclosure",
        DataSource::DartDisclosureApi => "DartDisclosureApi",
        DataSource::DartDisclosureRss => "DartDisclosureRss",
        DataSource::DartFundamentals => "DartFundamentals",
        DataSource::KindCorpList => "KindCorpList",
        DataSource::Hankyung => "Hankyung",
        DataSource::Maekyung => "Maekyung",
        DataSource::Yonhap => "Yonhap",
        DataSource::Edaily => "Edaily",
        DataSource::SegyeFinance => "SegyeFinance",
        DataSource::GoogleNews => "GoogleNews",
        DataSource::WebSearch => "WebSearch",
        DataSource::YahooFinance => "YahooFinance",
        DataSource::SecEdgar => "SecEdgar",
        DataSource::BankOfKorea => "BankOfKorea",
        DataSource::FederalReserve => "FederalReserve",
        DataSource::UsTreasury => "UsTreasury",
        DataSource::Fred => "Fred",
    }
}

const fn disclosure_name(source: &DisclosureSource) -> &'static str {
    match source {
        DisclosureSource::Kind => "Kind",
        DisclosureSource::Dart => "Dart",
        DisclosureSource::SecEdgar => "SecEdgar",
    }
}

fn source_word(source: &InformationSource) -> &'static str {
    match source {
        InformationSource::Web => "Web",
        InformationSource::News(news) => {
            source_name(feed_data_source(&FeedSource::News(news.clone())))
        }
        InformationSource::Disclosure(disclosure) => disclosure_name(disclosure),
    }
}

pub(crate) fn receipt_text(item: &Disclosure) -> &str {
    match item.key().receipt_no() {
        ReceiptNo::Dart(number) => number.as_str(),
        ReceiptNo::Kind(number) => number.as_str(),
        ReceiptNo::SecEdgar(number) => number.as_str(),
    }
}

fn published_text(published: PublicationTime, day: Option<CalendarDate>) -> Option<String> {
    match published {
        PublicationTime::Known(at) => kst_instant(at),
        PublicationTime::NotProvided => {
            day.map(|found| format!("{}T00:00:00+09:00", date_text(found)))
        }
    }
}

fn disclosure_record(
    item: &Disclosure,
    published: PublicationTime,
    facts: Option<&Facts>,
) -> Result<Value, FeedNote> {
    let empty = Facts::default();
    let known = facts.unwrap_or(&empty);
    let at = published_text(published, known.day).ok_or(FeedNote::MissingTime)?;
    let company = known.company.clone().ok_or(FeedNote::MissingCompany)?;
    Ok(json!({
        "kind": OutFile::Disclosure.kind(),
        "source": disclosure_name(&item.key().source()),
        "id": receipt_text(item),
        "published_at": at,
        "company": company,
        "symbol": known.symbol,
        "title": item.collected().title().as_untrusted_str(),
        "url": item.collected().url().as_str(),
    }))
}

fn news_record(item: &NewsItem, published: PublicationTime) -> Result<Value, FeedNote> {
    let at = published_text(published, None).ok_or(FeedNote::MissingTime)?;
    let url = item.collected().url().as_str();
    Ok(json!({
        "kind": OutFile::News.kind(),
        "source": source_word(item.collected().source()),
        "id": url,
        "published_at": at,
        "title": item.collected().title().as_untrusted_str(),
        "url": url,
    }))
}

const fn unit_word(unit: MacroUnit) -> &'static str {
    match unit {
        MacroUnit::Percent => "percent",
        MacroUnit::IndexPoints => "index_points",
        MacroUnit::Usd => "usd",
        MacroUnit::KrwPerUsd => "krw_per_usd",
    }
}

pub(crate) fn macro_record(source: DataSource, observation: &MacroObservation) -> Value {
    let fact = observation.fact();
    json!({
        "kind": OutFile::MacroObservation.kind(),
        "source": source_name(source),
        "series": observation.series().as_str(),
        "date": date_text(fact.as_of()),
        "value": fact.value().amount().as_decimal().to_string(),
        "unit": unit_word(fact.unit()),
    })
}
