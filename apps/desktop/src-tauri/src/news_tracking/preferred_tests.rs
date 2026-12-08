use super::{
    MatchName, MatchNameClarity, MatchNameRole, aliases_of, match_names, preferred_parent_links,
};
use crate::collected_links::{LinkingTimes, TitleLinker, relink_recent_with_parents};
use crate::deep_research_flow::deep_research_prompt_source;
use crate::holdings_link::InstrumentDirectory;
use crate::mcp_sources::StoredNews;
use application::{
    CollectedEntry, CollectedItemHandle, CollectedItemQuery, CollectedItemReads, CollectedKind,
    CollectedTimes, InformationKey, InformationLinks, LookbackDays, NewsDataSettings,
    NewsDataSettingsRepository, NewsToolReads, ObservedCollectedItem, PublicationTime, StockAlias,
    SystemPortError, TrackedInstrument, WriteCompleted,
};
use domain::{
    CommonShare, Currency, DartReceiptNo, Disclosure, DisplayInstrumentName, InstrumentId,
    KnownMarket, KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode,
    MasterInstrument, MasterInstrumentRow, MasterSecurityType, Nanosecond, NewsItem, NewsSource,
    NormalizedUrl, NxtTrading, OffsetSeconds, ReceiptNo, Symbol, Timestamp, TradingSuspension,
    UnixSeconds, UntrustedText,
};
use sources::{
    MatchDictionaryEntry, MatchNameAmbiguity, MatchNameKind, NewsLinkHints, StockMatcher,
    with_alias_searches,
};
use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::{Arc, RwLock};

const NOW: i64 = 1_795_000_000;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}

fn sym(code: &str) -> Symbol {
    Symbol::try_new(code).expect("종목코드")
}

fn id(code: &str) -> InstrumentId {
    InstrumentId::try_new(code).expect("종목")
}

fn kr_master(
    instrument_id: &str,
    symbol: &str,
    name: &str,
    common_share: CommonShare,
) -> MasterInstrument {
    MasterInstrument::try_new(MasterInstrumentRow {
        listing_market: MasterCode::try_new("KOSPI").expect("시장"),
        symbol: sym(symbol),
        instrument_id: id(instrument_id),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        security_type: MasterSecurityType::from_code(MasterCode::try_new("STOCK").expect("유형")),
        currency: Currency::Krw,
        listing_status: ListingStatus::Active,
        common_share,
        korean_detail: Some(KoreanMasterDetail {
            liquidation: LiquidationTrading::Regular,
            krx: TradingSuspension::Clear,
            nxt: NxtTrading::Unsupported,
        }),
        observed_at: at(NOW),
    })
    .expect("마스터")
}

fn tracked_item(
    symbol: &str,
    name: &str,
    aliases: Vec<application::AliasName>,
) -> TrackedInstrument {
    TrackedInstrument {
        symbol: sym(symbol),
        market: KnownMarket::Kr,
        name: DisplayInstrumentName::try_new(name).expect("이름"),
        aliases,
    }
}

fn hyundai_directory() -> InstrumentDirectory {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("KR7005380001", "005380", "현대차", CommonShare::Common),
        kr_master("KR7005382007", "005387", "현대차2우B", CommonShare::Other),
        kr_master("KR7001680005", "001680", "대상", CommonShare::Common),
        kr_master("KR7001681003", "001685", "대상우", CommonShare::Other),
    ]);
    directory
}

struct RealMatcherLinker;

impl TitleLinker for RealMatcherLinker {
    fn instruments_in(&self, _title: &UntrustedText, _aliases: &[StockAlias]) -> Vec<InstrumentId> {
        Vec::new()
    }

    fn instruments_named(&self, title: &UntrustedText, names: &[MatchName]) -> Vec<InstrumentId> {
        let entries = names
            .iter()
            .filter_map(|name| {
                MatchDictionaryEntry::new(
                    name.instrument.clone(),
                    &name.name,
                    match name.role {
                        MatchNameRole::Official => MatchNameKind::Official,
                        MatchNameRole::Alias => MatchNameKind::Alias,
                    },
                    match name.clarity {
                        MatchNameClarity::Distinct => MatchNameAmbiguity::Distinct,
                        MatchNameClarity::NeedsContext => MatchNameAmbiguity::CommonNoun,
                    },
                )
            })
            .collect();
        StockMatcher::new(entries)
            .match_title(title)
            .matched()
            .to_vec()
    }
}

struct MemoryCollectedStore {
    items: RwLock<Vec<ObservedCollectedItem>>,
}

impl MemoryCollectedStore {
    fn new(items: Vec<ObservedCollectedItem>) -> Self {
        Self {
            items: RwLock::new(items),
        }
    }

    fn instruments_of(&self, handle: &str) -> Vec<String> {
        self.items
            .read()
            .expect("잠금")
            .iter()
            .find(|item| item.handle.as_str() == handle)
            .map_or_else(Vec::new, |item| {
                item.instruments
                    .iter()
                    .map(|instrument| instrument.as_str().to_owned())
                    .collect()
            })
    }
}

impl CollectedTimes for MemoryCollectedStore {
    fn record_times(
        &self,
        entry: &CollectedEntry,
        published_at: PublicationTime,
        collected_at: Timestamp,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let mut items = self.items.write().expect("잠금");
        let next = items.len().saturating_add(1);
        let prefix = match entry {
            CollectedEntry::News(_) => "n",
            CollectedEntry::Disclosure(_) => "d",
        };
        items.push(ObservedCollectedItem {
            handle: CollectedItemHandle::try_new(&format!("{prefix}-{next}")).expect("핸들"),
            entry: entry.clone(),
            published_at,
            collected_at,
            instruments: Vec::new(),
        });
        ready(Ok(WriteCompleted))
    }
}

impl CollectedItemReads for MemoryCollectedStore {
    fn collected_since(
        &self,
        kind: CollectedKind,
        since: Timestamp,
    ) -> impl Future<Output = Result<Vec<ObservedCollectedItem>, SystemPortError>> + Send {
        let items = self
            .items
            .read()
            .expect("잠금")
            .iter()
            .filter(|item| {
                let item_kind = match item.entry {
                    CollectedEntry::News(_) => CollectedKind::News,
                    CollectedEntry::Disclosure(_) => CollectedKind::Disclosure,
                };
                item_kind == kind && item.collected_at >= since
            })
            .cloned()
            .collect();
        ready(Ok(items))
    }

    fn collected_item(
        &self,
        handle: &CollectedItemHandle,
    ) -> impl Future<Output = Result<Option<ObservedCollectedItem>, SystemPortError>> + Send {
        let found = self
            .items
            .read()
            .expect("잠금")
            .iter()
            .find(|item| &item.handle == handle)
            .cloned();
        ready(Ok(found))
    }
}

impl InformationLinks for MemoryCollectedStore {
    fn set_instruments(
        &self,
        item: &InformationKey,
        instruments: &[InstrumentId],
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let mut items = self.items.write().expect("잠금");
        for row in items.iter_mut() {
            let matches_key = match (&row.entry, item) {
                (CollectedEntry::News(news), InformationKey::News(_, url)) => {
                    news.collected().url() == url
                }
                (CollectedEntry::Disclosure(filing), InformationKey::Disclosure(target)) => {
                    filing.key() == target
                }
                _ => false,
            };
            if matches_key {
                row.instruments = instruments.to_vec();
            }
        }
        ready(Ok(WriteCompleted))
    }
}

impl NewsDataSettingsRepository for MemoryCollectedStore {
    fn load(
        &self,
    ) -> impl Future<Output = Result<Option<NewsDataSettings>, SystemPortError>> + Send {
        ready(Ok(None))
    }

    fn store(
        &self,
        _settings: &NewsDataSettings,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }
}

fn dart_disclosure(receipt: &str, title: &str) -> CollectedEntry {
    CollectedEntry::Disclosure(Disclosure::new(
        ReceiptNo::Dart(DartReceiptNo::try_new(receipt).expect("접수")),
        NormalizedUrl::try_new(&format!(
            "https://dart.fss.or.kr/dsaf001/main.do?rcpNo={receipt}"
        ))
        .expect("주소"),
        UntrustedText::try_new(title).expect("제목"),
        None,
    ))
}

#[test]
fn preferred_share_gets_parent_name_alias_clarity_rules_and_google_search_entry() {
    let directory = hyundai_directory();
    let pref_aliases = aliases_of(&[], &directory, &sym("005387"));
    let alias_texts: Vec<&str> = pref_aliases
        .iter()
        .map(application::AliasName::as_str)
        .collect();
    assert_eq!(alias_texts, vec!["현대차"]);

    let tracked = vec![
        tracked_item("005387", "현대차2우B", pref_aliases),
        tracked_item(
            "001685",
            "대상우",
            aliases_of(&[], &directory, &sym("001685")),
        ),
    ];
    let searches = with_alias_searches(tracked.clone());
    let search_names: Vec<&str> = searches.iter().map(|item| item.name.as_str()).collect();
    assert!(search_names.contains(&"현대차"));
    assert!(search_names.contains(&"대상"));

    let names = match_names(&tracked, &[], &directory);
    assert!(names.contains(&MatchName {
        instrument: id("005387"),
        name: String::from("현대차"),
        role: MatchNameRole::Alias,
        clarity: MatchNameClarity::Distinct,
    }));
    assert!(names.contains(&MatchName {
        instrument: id("005387"),
        name: String::from("005380"),
        role: MatchNameRole::Alias,
        clarity: MatchNameClarity::Distinct,
    }));
    assert!(names.contains(&MatchName {
        instrument: id("001685"),
        name: String::from("대상"),
        role: MatchNameRole::Alias,
        clarity: MatchNameClarity::NeedsContext,
    }));
    let links = preferred_parent_links(&tracked, &directory);
    assert_eq!(links.get(&id("005380")), Some(&vec![id("005387")]));
    assert_eq!(links.get(&id("001680")), Some(&vec![id("001685")]));
}

#[test]
fn preferred_and_common_held_together_link_news_and_dart_disclosures_without_conflict() {
    let directory = hyundai_directory();
    let tracked = vec![
        tracked_item("005380", "현대차", Vec::new()),
        tracked_item(
            "005387",
            "현대차2우B",
            aliases_of(&[], &directory, &sym("005387")),
        ),
    ];
    let names = match_names(&tracked, &[], &directory);
    let parent_links = preferred_parent_links(&tracked, &directory);
    let store = MemoryCollectedStore::new(Vec::new());
    let hints = NewsLinkHints::default();
    let dart_url =
        NormalizedUrl::try_new("https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261112000021")
            .expect("주소");
    hints.remember(&dart_url, id("005380"));
    let news = CollectedEntry::News(NewsItem::new(
        NewsSource::Hankyung,
        NormalizedUrl::try_new("https://www.hankyung.com/article/hmc-1").expect("주소"),
        UntrustedText::try_new("현대차, 북미 하이브리드 판매 사상 최대").expect("제목"),
        None,
    ));
    let filing = dart_disclosure("20261112000021", "현대자동차 - 주요사항보고서");
    let times = LinkingTimes::new(&store, Some(&RealMatcherLinker))
        .with_names(&names, Some(&hints))
        .with_parent_links(&parent_links);
    tauri::async_runtime::block_on(async {
        let WriteCompleted = times
            .record_times(&news, PublicationTime::Known(at(NOW - 10)), at(NOW))
            .await
            .expect("뉴스");
        let WriteCompleted = times
            .record_times(&filing, PublicationTime::NotProvided, at(NOW))
            .await
            .expect("공시");
    });
    assert_eq!(
        store.instruments_of("n-1"),
        vec![String::from("005380"), String::from("005387")]
    );
    assert_eq!(
        store.instruments_of("d-2"),
        vec![String::from("005380"), String::from("005387")]
    );
}

#[test]
fn relink_and_stored_news_expose_parent_disclosures_for_preferred_only_holder() {
    let directory = hyundai_directory();
    let tracked = vec![tracked_item(
        "005387",
        "현대차2우B",
        aliases_of(&[], &directory, &sym("005387")),
    )];
    let names = match_names(&tracked, &[], &directory);
    let parent_links: BTreeMap<InstrumentId, Vec<InstrumentId>> =
        preferred_parent_links(&tracked, &directory);
    let existing = ObservedCollectedItem {
        handle: CollectedItemHandle::try_new("d-1").expect("핸들"),
        entry: dart_disclosure("20261112000031", "현대자동차 - 연결재무제표기준영업실적"),
        published_at: PublicationTime::Known(at(NOW - 30)),
        collected_at: at(NOW - 20),
        instruments: vec![id("005380")],
    };
    let pref_only = ObservedCollectedItem {
        handle: CollectedItemHandle::try_new("d-2").expect("핸들"),
        entry: dart_disclosure("20261112000032", "현대차2우B 배당 기준일 안내"),
        published_at: PublicationTime::Known(at(NOW - 15)),
        collected_at: at(NOW - 10),
        instruments: vec![id("005387")],
    };
    let store = Arc::new(MemoryCollectedStore::new(vec![existing, pref_only]));
    let clock = Arc::new(testkit_ports::SteppedClock::new(at(NOW)));
    let reader = StoredNews::new(Arc::clone(&store), clock).with_directory(directory);
    let pref_query = CollectedItemQuery {
        symbol: Some(sym("005387")),
        keyword: None,
        lookback: LookbackDays::try_new(7).expect("기간"),
    };
    let common_query = CollectedItemQuery {
        symbol: Some(sym("005380")),
        keyword: None,
        lookback: LookbackDays::try_new(7).expect("기간"),
    };
    tauri::async_runtime::block_on(async {
        let pref_before = reader.disclosures(&pref_query).await.expect("조회");
        assert_eq!(pref_before.len(), 2);
        let common_before = reader.disclosures(&common_query).await.expect("조회");
        assert_eq!(common_before.len(), 1);
        let changed = relink_recent_with_parents(
            store.as_ref(),
            &RealMatcherLinker,
            &names,
            Some(&parent_links),
            at(NOW - 100),
        )
        .await
        .expect("재연결");
        assert_eq!(changed, 1);
    });
    assert_eq!(
        store.instruments_of("d-1"),
        vec![String::from("005380"), String::from("005387")]
    );
    let deep_prompt = deep_research_prompt_source();
    assert!(deep_prompt.contains("rationale"));
    assert!(deep_prompt.contains("counterargument"));
    assert!(deep_prompt.contains("한국어"));
}
