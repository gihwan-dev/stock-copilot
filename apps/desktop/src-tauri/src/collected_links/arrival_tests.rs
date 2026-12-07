use super::{LinkingTimes, TitleLinker};
use crate::wake_triggers::ArrivalLog;
use application::{
    AliasName, CollectedEntry, CollectedTimes, InformationKey, InformationLinks, LinkedArrival,
    NewsDataSettings, NewsDataSettingsChange, NewsDataSettingsRepository, PublicationTime,
    StockAlias, SystemPortError, WriteCompleted,
};
use domain::{
    InstrumentId, Nanosecond, NewsItem, NewsSource, NormalizedUrl, OffsetSeconds, Timestamp,
    UnixSeconds, UntrustedText,
};
use std::future::{Future, ready};

struct Store(NewsDataSettings);

impl CollectedTimes for Store {
    fn record_times(
        &self,
        _entry: &CollectedEntry,
        _published_at: PublicationTime,
        _collected_at: Timestamp,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }
}

impl InformationLinks for Store {
    fn set_instruments(
        &self,
        _item: &InformationKey,
        _instruments: &[InstrumentId],
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }
}

impl NewsDataSettingsRepository for Store {
    fn load(
        &self,
    ) -> impl Future<Output = Result<Option<NewsDataSettings>, SystemPortError>> + Send {
        ready(Ok(Some(self.0.clone())))
    }

    fn store(
        &self,
        _settings: &NewsDataSettings,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }
}

struct ContainsAlias;

impl TitleLinker for ContainsAlias {
    fn instruments_in(&self, title: &UntrustedText, aliases: &[StockAlias]) -> Vec<InstrumentId> {
        aliases
            .iter()
            .filter(|alias| title.as_untrusted_str().contains(alias.alias.as_str()))
            .map(|alias| alias.instrument.clone())
            .collect()
    }
}

fn samsung() -> InstrumentId {
    InstrumentId::try_new("005930").expect("종목")
}

fn store() -> Store {
    let mut settings = NewsDataSettings::initial();
    settings
        .apply(NewsDataSettingsChange::AddAlias(StockAlias {
            instrument: samsung(),
            alias: AliasName::try_new("삼성전자").expect("약칭"),
        }))
        .expect("약칭 추가");
    Store(settings)
}

fn news(path: &str, title: &str) -> CollectedEntry {
    CollectedEntry::News(NewsItem::new(
        NewsSource::Yonhap,
        NormalizedUrl::try_new(&format!("https://www.yna.co.kr/{path}")).expect("주소"),
        UntrustedText::try_new(title).expect("제목"),
        None,
    ))
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

#[test]
fn linked_items_are_recorded_as_arrivals_with_their_times() {
    let store = store();
    let log = ArrivalLog::default();
    let times = LinkingTimes::new(&store, Some(&ContainsAlias)).recording(&log);
    tauri::async_runtime::block_on(async {
        let WriteCompleted = times
            .record_times(
                &news("a", "삼성전자 실적"),
                PublicationTime::Known(at(100)),
                at(200),
            )
            .await
            .expect("기록");
        let WriteCompleted = times
            .record_times(
                &news("b", "환율 하락"),
                PublicationTime::NotProvided,
                at(300),
            )
            .await
            .expect("기록");
    });
    assert_eq!(
        log.arrivals(),
        vec![LinkedArrival {
            entry: news("a", "삼성전자 실적"),
            published_at: PublicationTime::Known(at(100)),
            collected_at: at(200),
            instruments: vec![samsung()],
        }]
    );
}

#[test]
fn linking_without_a_log_records_nothing_extra() {
    let store = store();
    let log = ArrivalLog::default();
    let times = LinkingTimes::new(&store, Some(&ContainsAlias));
    let WriteCompleted = tauri::async_runtime::block_on(times.record_times(
        &news("a", "삼성전자 실적"),
        PublicationTime::NotProvided,
        at(200),
    ))
    .expect("기록");
    assert_eq!(times.linked(), 1);
    assert_eq!(log.arrivals(), Vec::new());
}
