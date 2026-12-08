use std::future::{Future, ready};

use application::{
    Clock, CollectedEntry, CollectedItemHandle, CollectedItemReads, CollectedKind,
    ObservedCollectedItem, PublicationTime, ResearchEvidenceSource, SettingsRepository,
    SystemPortError, ThesisRepository, WriteCompleted,
};
use domain::{
    CommonShare, Currency, DartReceiptNo, Disclosure, DisplayInstrumentName, EvidenceKind,
    InstrumentId, InvestorProfile, KoreanMasterDetail, LiquidationTrading, ListingStatus,
    MasterCode, MasterInstrument, MasterInstrumentRow, MasterSecurityType, Nanosecond, NewsItem,
    NewsSource, NormalizedUrl, NxtTrading, OffsetSeconds, ReceiptNo, RiskSettings, Symbol, Thesis,
    Timestamp, TradingSuspension, UnixSeconds, UntrustedText,
};

use super::ProductEvidenceSource;
use crate::holdings_link::InstrumentDirectory;

const NOW: i64 = 1_795_000_000;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0_u32),
        OffsetSeconds::new(0_i32),
    )
    .expect("시각")
}

fn sym(code: &str) -> Symbol {
    Symbol::try_new(code).expect("종목코드")
}

fn id(value: &str) -> InstrumentId {
    InstrumentId::try_new(value).expect("종목 ID")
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

fn hyundai_directory() -> InstrumentDirectory {
    let directory = InstrumentDirectory::default();
    directory.replace(&[
        kr_master("KR7005380001", "005380", "현대차", CommonShare::Common),
        kr_master("KR7005382007", "005387", "현대차2우B", CommonShare::Other),
        kr_master("KR7005930003", "005930", "삼성전자", CommonShare::Common),
    ]);
    directory
}

fn news_row(handle: &str, url: &str, title: &str, instruments: &[&str]) -> ObservedCollectedItem {
    ObservedCollectedItem {
        handle: CollectedItemHandle::try_new(handle).expect("핸들"),
        entry: CollectedEntry::News(NewsItem::new(
            NewsSource::Hankyung,
            NormalizedUrl::try_new(url).expect("주소"),
            UntrustedText::try_new(title).expect("제목"),
            None,
        )),
        published_at: PublicationTime::Known(at(NOW - 3_600)),
        collected_at: at(NOW - 3_000),
        instruments: instruments.iter().map(|code| id(code)).collect(),
    }
}

fn disclosure_row(
    handle: &str,
    receipt: &str,
    title: &str,
    instruments: &[&str],
) -> ObservedCollectedItem {
    ObservedCollectedItem {
        handle: CollectedItemHandle::try_new(handle).expect("핸들"),
        entry: CollectedEntry::Disclosure(Disclosure::new(
            ReceiptNo::Dart(DartReceiptNo::try_new(receipt).expect("접수번호")),
            NormalizedUrl::try_new(&format!(
                "https://dart.fss.or.kr/dsaf001/main.do?rcpNo={receipt}"
            ))
            .expect("주소"),
            UntrustedText::try_new(title).expect("제목"),
            None,
        )),
        published_at: PublicationTime::NotProvided,
        collected_at: at(NOW - 1_800),
        instruments: instruments.iter().map(|code| id(code)).collect(),
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        at(NOW)
    }
}

struct MemoryEvidenceStore {
    rows: Vec<ObservedCollectedItem>,
}

impl SettingsRepository for MemoryEvidenceStore {
    fn store_profile(
        &self,
        _profile: &InvestorProfile,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }

    fn profile(
        &self,
    ) -> impl Future<Output = Result<Option<InvestorProfile>, SystemPortError>> + Send {
        ready(Ok(None))
    }

    fn store_risk_settings(
        &self,
        _settings: &RiskSettings,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }

    fn risk_settings(
        &self,
    ) -> impl Future<Output = Result<Option<RiskSettings>, SystemPortError>> + Send {
        ready(Ok(None))
    }
}

impl ThesisRepository for MemoryEvidenceStore {
    fn store(
        &self,
        _instrument: &InstrumentId,
        _thesis: &Thesis,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        ready(Ok(WriteCompleted))
    }

    fn load(
        &self,
        _instrument: &InstrumentId,
    ) -> impl Future<Output = Result<Option<Thesis>, SystemPortError>> + Send {
        ready(Ok(None))
    }
}

impl CollectedItemReads for MemoryEvidenceStore {
    fn collected_since(
        &self,
        kind: CollectedKind,
        since: Timestamp,
    ) -> impl Future<Output = Result<Vec<ObservedCollectedItem>, SystemPortError>> + Send {
        let matched = self
            .rows
            .iter()
            .filter(|row| {
                let row_kind = match row.entry {
                    CollectedEntry::News(_) => CollectedKind::News,
                    CollectedEntry::Disclosure(_) => CollectedKind::Disclosure,
                };
                row_kind == kind && row.collected_at >= since
            })
            .cloned()
            .collect();
        ready(Ok(matched))
    }

    fn collected_item(
        &self,
        handle: &CollectedItemHandle,
    ) -> impl Future<Output = Result<Option<ObservedCollectedItem>, SystemPortError>> + Send {
        let found = self.rows.iter().find(|row| &row.handle == handle).cloned();
        ready(Ok(found))
    }
}

fn sample_store() -> MemoryEvidenceStore {
    MemoryEvidenceStore {
        rows: vec![
            news_row(
                "n-pref",
                "https://www.hankyung.com/article/pref-1",
                "현대차2우B 배당 확대 기대",
                &["005387"],
            ),
            news_row(
                "n-parent",
                "https://www.hankyung.com/article/parent-1",
                "현대차 북미 하이브리드 판매 증가",
                &["005380"],
            ),
            news_row(
                "n-other",
                "https://www.hankyung.com/article/other-1",
                "삼성전자 메모리 출하량 확대",
                &["005930"],
            ),
            disclosure_row(
                "d-pref",
                "20261112000031",
                "현대차2우B 현금배당 결정",
                &["005387"],
            ),
            disclosure_row(
                "d-parent",
                "20261112000032",
                "현대자동차 주요사항보고서",
                &["005380"],
            ),
        ],
    }
}

fn contents_of(items: &[domain::EvidenceItem], wanted: EvidenceKind) -> Vec<&str> {
    items
        .iter()
        .filter(|item| item.kind() == wanted)
        .map(|item| item.content().as_untrusted_str())
        .collect()
}

#[test]
fn opaque_preferred_share_gathers_own_symbol_and_parent_common_news_and_disclosures() {
    let directory = hyundai_directory();
    let store = sample_store();
    let clock = FixedClock;
    let source = ProductEvidenceSource {
        store: &store,
        market: None,
        directory: &directory,
        clock: &clock,
    };

    let pref_evidence = tauri::async_runtime::block_on(source.gather(&id("KR7005382007")))
        .expect("우선주 심층 조사 증거");
    assert_eq!(
        contents_of(&pref_evidence, EvidenceKind::News),
        vec![
            "현대차2우B 배당 확대 기대",
            "현대차 북미 하이브리드 판매 증가",
        ],
        "불투명 우선주 ID 조회 시 우선주 종목코드(005387)와 본주 종목코드(005380) 기사가 모두 수집돼야 한다",
    );
    assert_eq!(
        contents_of(&pref_evidence, EvidenceKind::Disclosure),
        vec!["현대차2우B 현금배당 결정", "현대자동차 주요사항보고서"],
        "불투명 우선주 ID 조회 시 우선주 공시와 본주 공시가 모두 수집돼야 한다",
    );

    let common_evidence = tauri::async_runtime::block_on(source.gather(&id("KR7005380001")))
        .expect("본주 심층 조사 증거");
    assert_eq!(
        contents_of(&common_evidence, EvidenceKind::News),
        vec!["현대차 북미 하이브리드 판매 증가"],
        "본주 조회 시 우선주 전용 기사는 섞이지 않아야 한다",
    );
}
