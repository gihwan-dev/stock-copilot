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

use crate::account_guard::{AccountNumbers, Mention, Origin};
use crate::env::CollectEnvVar;
use crate::feeds_progress::PageMark;
use crate::feeds_store::Arrival;
use crate::sync_report::{NoteEntry, SourceEntry};
use crate::toss_records::{Acceptance, OutFile, accepted, date_text, field_shape, kst_instant};
use crate::toss_store::Counts;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FeedFailure {
    Unavailable,
    Shape,
    Denied,
    RateLimited,
    Partial,
    CapReached,
    Internal,
    Rejected,
    Storage,
    AccountMatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Health {
    Broken,
    Kept,
}

impl FeedFailure {
    pub(crate) const fn health(self) -> Health {
        match self {
            Self::Unavailable
            | Self::Shape
            | Self::Denied
            | Self::RateLimited
            | Self::Partial
            | Self::CapReached
            | Self::Internal => Health::Broken,
            Self::Rejected | Self::Storage | Self::AccountMatch => Health::Kept,
        }
    }
}

impl fmt::Display for FeedFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unavailable => "연결 실패",
            Self::Shape => "응답 형식",
            Self::Denied => "인증 거부",
            Self::RateLimited => "요청 한도",
            Self::Partial => "일부만 받음",
            Self::CapReached => "상한 도달 가능 누락",
            Self::Internal => "내부 오류",
            Self::Rejected => "레코드 거부",
            Self::Storage => "저장 실패",
            Self::AccountMatch => "계좌번호 일치",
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
    Repaired,
    Truncated,
    LongAddress,
}

impl FeedNote {
    const fn label(self) -> &'static str {
        match self {
            Self::MissingTime => "시각 없음",
            Self::MissingCompany => "회사명 없음",
            Self::Unreadable => "읽지 못한 항목",
            Self::Repaired => "손상 복구",
            Self::Truncated => "잘림",
            Self::LongAddress => "주소 김",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Remark {
    FallbackForApi,
    EarlierGap,
}

impl fmt::Display for Remark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::FallbackForApi => "DART API 실패로 대신 수집",
            Self::EarlierGap => "이전 날 공백 가능",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Cap {
    #[default]
    Clear,
    Reached(BTreeSet<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gap {
    Covered,
    Possible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cut {
    Whole,
    Clipped,
}

#[derive(Debug)]
struct Shaped {
    value: Value,
    cut: Cut,
}

const TEXT_LIMIT: usize = 2000;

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
    pub(crate) error: Option<InformationError>,
    pub(crate) remarks: BTreeSet<Remark>,
    pub(crate) pages: BTreeMap<CalendarDate, PageMark>,
    pub(crate) cap: Cap,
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
            error: None,
            remarks: BTreeSet::new(),
            pages: BTreeMap::new(),
            cap: Cap::Clear,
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

    pub(crate) fn fault(&mut self, error: InformationError) {
        self.fail(FeedFailure::from(error));
        self.error = Some(self.error.unwrap_or(error));
    }

    pub(crate) fn remark(&mut self, remark: Remark) {
        let _fresh = self.remarks.insert(remark);
    }

    pub(crate) fn gap(&mut self, gap: Gap) {
        match gap {
            Gap::Covered => {}
            Gap::Possible => self.remark(Remark::EarlierGap),
        }
    }

    pub(crate) fn health(&self) -> Health {
        if self.failures.iter().any(|failure| match failure.health() {
            Health::Broken => true,
            Health::Kept => false,
        }) {
            Health::Broken
        } else {
            Health::Kept
        }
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

    pub(crate) fn screen(&mut self, guard: &AccountNumbers) {
        let before = self.records.len();
        let kind = self.file;
        self.records.retain(|record| {
            match guard.mentions_value(record, Origin::Feeds, |fields, field| {
                field_shape(kind, fields, field)
            }) {
                Mention::Clear => true,
                Mention::Found => false,
            }
        });
        let dropped = before.saturating_sub(self.records.len());
        if dropped > 0 {
            self.skipped = self.skipped.saturating_add(dropped);
            self.fail(FeedFailure::AccountMatch);
        }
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

    fn unwrap_shaped(&mut self, shaped: Shaped) -> Value {
        match shaped.cut {
            Cut::Whole => {}
            Cut::Clipped => self.note(FeedNote::Truncated, 1),
        }
        shaped.value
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
                (CollectedEntry::Disclosure(_) | CollectedEntry::News(_), _) => {
                    self.skip();
                    self.fail(FeedFailure::Internal);
                    continue;
                }
            };
            let value = record.map(|shaped| self.unwrap_shaped(shaped));
            self.offer(value);
        }
    }
}

#[derive(Debug)]
pub(crate) struct Line<'row> {
    pub(crate) row: &'row Row,
    pub(crate) counts: Option<Counts>,
}

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = source_name(self.row.source);
        match self.counts {
            Some(found) => write!(
                f,
                "{name}: 새 항목 {}, 건너뜀 {}",
                found.added,
                found.present.saturating_add(self.row.skipped)
            )?,
            None => write!(
                f,
                "{name}: 받음 {}, 건너뜀 {}",
                self.row.records.len(),
                self.row.skipped
            )?,
        }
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
        if let Some(idle) = self.row.idle {
            write!(f, ", {idle}")?;
        }
        for remark in &self.row.remarks {
            write!(f, ", {remark}")?;
        }
        Ok(())
    }
}

impl Line<'_> {
    pub(crate) fn entry(&self) -> SourceEntry {
        let (added, received, skipped) = match self.counts {
            Some(found) => (
                Some(found.added),
                None,
                found.present.saturating_add(self.row.skipped),
            ),
            None => (None, Some(self.row.records.len()), self.row.skipped),
        };
        SourceEntry {
            source: source_name(self.row.source).to_owned(),
            line: self.to_string(),
            added,
            received,
            skipped,
            notes: self
                .row
                .notes
                .iter()
                .map(|(note, count)| NoteEntry {
                    label: note.label().to_owned(),
                    count: *count,
                })
                .collect(),
            failures: self.row.failures.iter().map(ToString::to_string).collect(),
            remarks: self
                .row
                .idle
                .iter()
                .map(ToString::to_string)
                .chain(self.row.remarks.iter().map(ToString::to_string))
                .collect(),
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

fn clip(text: &str, cut: &mut Cut) -> String {
    match text.char_indices().nth(TEXT_LIMIT) {
        Some((end, _letter)) => {
            *cut = Cut::Clipped;
            text.get(..end).map_or_else(String::new, str::to_owned)
        }
        None => text.to_owned(),
    }
}

fn address(url: &str) -> Result<&str, FeedNote> {
    if url.chars().count() > TEXT_LIMIT {
        Err(FeedNote::LongAddress)
    } else {
        Ok(url)
    }
}

fn disclosure_record(
    item: &Disclosure,
    published: PublicationTime,
    facts: Option<&Facts>,
) -> Result<Shaped, FeedNote> {
    let empty = Facts::default();
    let known = facts.unwrap_or(&empty);
    let at = published_text(published, known.day).ok_or(FeedNote::MissingTime)?;
    let named = known.company.as_deref().ok_or(FeedNote::MissingCompany)?;
    let url = address(item.collected().url().as_str())?;
    let mut cut = Cut::Whole;
    let company = clip(named, &mut cut);
    let title = clip(item.collected().title().as_untrusted_str(), &mut cut);
    let value = json!({
        "kind": OutFile::Disclosure.kind(),
        "source": disclosure_name(&item.key().source()),
        "id": receipt_text(item),
        "published_at": at,
        "company": company,
        "symbol": known.symbol,
        "title": title,
        "url": url,
    });
    Ok(Shaped { value, cut })
}

fn news_record(item: &NewsItem, published: PublicationTime) -> Result<Shaped, FeedNote> {
    let at = published_text(published, None).ok_or(FeedNote::MissingTime)?;
    let url = address(item.collected().url().as_str())?;
    let mut cut = Cut::Whole;
    let title = clip(item.collected().title().as_untrusted_str(), &mut cut);
    let value = json!({
        "kind": OutFile::News.kind(),
        "source": source_word(item.collected().source()),
        "id": url,
        "published_at": at,
        "title": title,
        "url": url,
    });
    Ok(Shaped { value, cut })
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use application::{CollectedEntry, PublicationTime};
    use domain::{DartReceiptNo, DataSource, Disclosure, NormalizedUrl, ReceiptNo, UntrustedText};

    use super::{Line, Row};
    use crate::feeds_store::Arrival;
    use crate::toss_records::OutFile;
    use crate::toss_store::Counts;

    #[test]
    fn an_entry_of_the_wrong_kind_is_an_internal_error_not_a_refused_record() {
        let disclosure = Disclosure::new(
            ReceiptNo::Dart(DartReceiptNo::try_new("20261209000001").expect("receipt")),
            NormalizedUrl::try_new("https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261209000001")
                .expect("url"),
            UntrustedText::try_new("보고서").expect("title"),
            None,
        );
        let mut row = Row::new(DataSource::Hankyung, OutFile::News);
        row.take_arrivals(
            vec![Arrival {
                entry: CollectedEntry::Disclosure(disclosure),
                published: PublicationTime::NotProvided,
            }],
            &BTreeMap::new(),
        );
        let shown = Line {
            row: &row,
            counts: Some(Counts::default()),
        }
        .to_string();
        assert_eq!(shown, "Hankyung: 새 항목 0, 건너뜀 1, 실패 내부 오류");
    }
}
