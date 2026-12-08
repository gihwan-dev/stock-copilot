use super::{LinkingTimes, TitleLinker};
use application::{
    AliasName, CollectedEntry, CollectedTimes, InformationKey, InformationLinks, NewsDataSettings,
    NewsDataSettingsChange, NewsDataSettingsRepository, PublicationTime, StockAlias,
    SystemPortError, WriteCompleted,
};
use domain::{InstrumentId, NewsItem, NewsSource, NormalizedUrl, Timestamp, UntrustedText};
use std::future::{Future, ready};
use std::sync::RwLock;

type Links = Vec<(InformationKey, Vec<InstrumentId>)>;

#[derive(Default)]
struct Store {
    settings: Option<NewsDataSettings>,
    times: RwLock<usize>,
    links: RwLock<Links>,
}

impl CollectedTimes for Store {
    fn record_times(
        &self,
        _entry: &CollectedEntry,
        _published_at: PublicationTime,
        _collected_at: Timestamp,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        if let Ok(mut times) = self.times.write() {
            *times = times.saturating_add(1);
        }
        ready(Ok(WriteCompleted))
    }
}

impl InformationLinks for Store {
    fn set_instruments(
        &self,
        item: &InformationKey,
        instruments: &[InstrumentId],
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        if let Ok(mut links) = self.links.write() {
            links.push((item.clone(), instruments.to_vec()));
        }
        ready(Ok(WriteCompleted))
    }
}

impl NewsDataSettingsRepository for Store {
    fn load(
        &self,
    ) -> impl Future<Output = Result<Option<NewsDataSettings>, SystemPortError>> + Send {
        ready(Ok(self.settings.clone()))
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

fn settings_with_alias() -> NewsDataSettings {
    let mut settings = NewsDataSettings::initial();
    settings
        .apply(NewsDataSettingsChange::AddAlias(StockAlias {
            instrument: samsung(),
            alias: AliasName::try_new("삼성전자").expect("약칭"),
        }))
        .expect("약칭 추가");
    settings
}

fn news(title: &str) -> CollectedEntry {
    CollectedEntry::News(NewsItem::new(
        NewsSource::Yonhap,
        NormalizedUrl::try_new("https://www.yna.co.kr/view/AKR1").expect("주소"),
        UntrustedText::try_new(title).expect("제목"),
        None,
    ))
}

fn at() -> Timestamp {
    Timestamp::from_parts(
        domain::UnixSeconds::new(1_790_000_000_i64),
        domain::Nanosecond::new(0_u32),
        domain::OffsetSeconds::new(0_i32),
    )
    .expect("시각")
}

fn record(store: &Store, linker: Option<&dyn TitleLinker>, title: &str) {
    let times = LinkingTimes::new(store, linker);
    let WriteCompleted = tauri::async_runtime::block_on(times.record_times(
        &news(title),
        PublicationTime::NotProvided,
        at(),
    ))
    .expect("기록");
}

#[test]
fn collected_titles_are_linked_to_instruments_through_the_alias_table() {
    let store = Store {
        settings: Some(settings_with_alias()),
        ..Store::default()
    };
    record(&store, Some(&ContainsAlias), "삼성전자 반도체 수출 증가");
    record(&store, Some(&ContainsAlias), "환율 하락");
    record(&store, None, "삼성전자 신제품");
    let links = store.links.read().expect("연결").clone();
    assert_eq!(
        links,
        vec![(
            InformationKey::News(
                NewsSource::Yonhap,
                NormalizedUrl::try_new("https://www.yna.co.kr/view/AKR1").expect("주소"),
            ),
            vec![samsung()],
        )],
        "매칭된 제목만, 연결기가 있을 때만"
    );
    assert_eq!(
        *store.times.read().expect("시각"),
        3_usize,
        "시각은 항상 남긴다"
    );
}

#[test]
fn nothing_is_linked_before_alias_settings_exist() {
    let store = Store::default();
    record(&store, Some(&ContainsAlias), "삼성전자 반도체");
    assert_eq!(store.links.read().expect("연결").len(), 0_usize);
}

#[test]
fn linked_instrument_ids_includes_parent_common_opaque_instrument_id() {
    use crate::holdings_link::InstrumentDirectory;
    use domain::{
        CommonShare, Currency, DisplayInstrumentName, KoreanMasterDetail, LiquidationTrading,
        ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType,
        NxtTrading, Symbol, TradingSuspension,
    };
    use std::collections::BTreeSet;

    let make_master = |instrument_id: &str, symbol: &str, name: &str, common_share: CommonShare| {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: Symbol::try_new(symbol).expect("종목코드"),
            instrument_id: InstrumentId::try_new(instrument_id).expect("종목식별자"),
            name: DisplayInstrumentName::try_new(name).expect("이름"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: at(),
        })
        .expect("마스터")
    };

    let directory = InstrumentDirectory::default();
    directory.replace(&[
        make_master("KR7005380001", "005380", "현대차", CommonShare::Common),
        make_master("KR7005382007", "005387", "현대차2우B", CommonShare::Other),
    ]);

    let preferred_opaque = InstrumentId::try_new("KR7005382007").expect("우선주");
    let preferred_symbol = InstrumentId::try_new("005387").expect("우선주 코드");
    let common_symbol = InstrumentId::try_new("005380").expect("본주 코드");
    let common_opaque = InstrumentId::try_new("KR7005380001").expect("본주");

    assert_eq!(
        super::linked_instrument_ids(&directory, &preferred_opaque),
        BTreeSet::from([
            preferred_opaque,
            preferred_symbol.clone(),
            common_symbol.clone(),
            common_opaque.clone(),
        ]),
        "우선주 불투명 식별자 조회 시 자기 코드와 본주 코드·본주 불투명 식별자를 모두 포함해야 한다",
    );
    assert_eq!(
        super::linked_instrument_ids(&directory, &preferred_symbol),
        BTreeSet::from([preferred_symbol, common_symbol, common_opaque]),
        "우선주 6자리 코드 조회 시에도 본주 코드와 본주 불투명 식별자를 함께 포함해야 한다",
    );
}
