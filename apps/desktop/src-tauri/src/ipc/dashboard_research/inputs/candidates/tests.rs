use super::{evidence, grounded, headlines, market_evidence};
use application::{
    CandlePriceBasis, CandleToolLine, CandlesToolView, CollectedEntry, PricedCandlesView,
    PublicationTime, TrackedInstrument,
};
use domain::{
    Currency, DisplayInstrumentName, EvidenceKind, KnownMarket, Money, Nanosecond, NewsItem,
    NewsSource, NormalizedUrl, NumericInput, OffsetSeconds, Symbol, Timestamp, UnixSeconds,
    UntrustedText,
};
use testkit_ports::{SteppedClock, tool_read_fakes::FixedMarketToolReads};

const NOW: i64 = 1_800_000_000;
fn at(seconds: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(seconds),
        Nanosecond::new(0),
        OffsetSeconds::new(0),
    )
    .expect("시각")
}
fn symbol(raw: &str) -> Symbol {
    Symbol::try_new(raw).expect("종목코드")
}
fn money(raw: &str) -> Money {
    Money::parse(&NumericInput::try_new(raw).expect("금액"), Currency::Usd).expect("달러")
}
fn target(ticker: &str, market: KnownMarket) -> TrackedInstrument {
    TrackedInstrument {
        symbol: symbol(ticker),
        name: DisplayInstrumentName::try_new(ticker).expect("종목명"),
        market,
        aliases: Vec::new(),
    }
}
fn day(time: i64, close: &str) -> CandleToolLine {
    let price = money(close);
    CandleToolLine {
        opened_at: at(time),
        open: price,
        high: price,
        low: price,
        close: price,
        volume: None,
    }
}
fn article(url: &str) -> CollectedEntry {
    CollectedEntry::News(NewsItem::new(
        NewsSource::Yonhap,
        NormalizedUrl::try_new(url).expect("URL"),
        UntrustedText::try_new("신규 설비 공시").expect("제목"),
        None,
    ))
}

#[test]
fn live_candles_are_dated_price_evidence_that_alone_cannot_support_a_candidate() {
    let candidate = target("NEW", KnownMarket::Us);
    let view = CandlesToolView {
        symbol: symbol("NEW"),
        market: KnownMarket::Us,
        collected_at: at(NOW),
        lines: vec![
            day(NOW - 60, "112"),
            day(NOW + 30, "999"),
            day(NOW - 86_400, "100"),
        ],
    };
    let market = FixedMarketToolReads::default()
        .with_candles(Ok(Some(view)))
        .with_candle_basis(CandlePriceBasis::Adjusted);
    let (rows, failed) = tauri::async_runtime::block_on(market_evidence(
        &market,
        &candidate,
        &SteppedClock::new(at(NOW)),
    ));
    assert!(!failed);
    assert_eq!(rows.len(), 1);
    let row = rows.first().expect("시세 근거");
    assert_eq!(row.kind, EvidenceKind::Quote);
    let text = row.source.title.as_untrusted_str();
    assert!(text.contains("100 달러") && text.contains("112 달러") && text.contains("수정"));
    assert!(!text.contains("999"));
    assert_eq!(grounded(&rows), None);
}

#[test]
fn another_symbols_or_future_bars_are_not_confirmation_and_no_evidence_is_no_candidate() {
    let prospect = target("NEW", KnownMarket::Us);
    let mut priced = PricedCandlesView {
        basis: CandlePriceBasis::Unadjusted,
        view: CandlesToolView {
            symbol: symbol("WRONG"),
            market: KnownMarket::Us,
            collected_at: at(NOW),
            lines: vec![day(NOW - 60, "110")],
        },
    };
    assert!(evidence::candles(&priced, &prospect, at(NOW)).is_none());
    priced.view.symbol = symbol("NEW");
    priced.view.collected_at = at(NOW + 60);
    assert!(evidence::candles(&priced, &prospect, at(NOW)).is_none());
    assert_eq!(grounded(&[]), None);
}

#[test]
fn original_publication_and_observation_have_separate_dates_and_only_public_verified_urls() {
    let news = article("https://www.yna.co.kr/view/ABC");
    let source = headlines::article(
        &news,
        PublicationTime::Known(at(NOW - 86_400)),
        at(NOW - 60),
        at(NOW),
    )
    .expect("보도");
    assert_eq!(source.observed_at, at(NOW - 60));
    assert!(
        source
            .title
            .as_untrusted_str()
            .contains(&crate::ipc::briefing::kst_iso(at(NOW - 86_400)).expect("발행일"))
    );
    assert!(source.title.as_untrusted_str().contains("www.yna.co.kr"));
    for (published, collected) in [
        (PublicationTime::NotProvided, NOW),
        (PublicationTime::Known(at(NOW - 604_801)), NOW),
        (PublicationTime::Known(at(NOW + 1)), NOW),
        (PublicationTime::Known(at(NOW)), NOW + 60),
    ] {
        assert!(headlines::article(&news, published, at(collected), at(NOW)).is_none());
    }
    for url in ["https://localhost/a", "https://127.0.0.1/a"] {
        assert_eq!(
            NormalizedUrl::try_new(url),
            Err(domain::UrlError::InvalidFormat)
        );
    }
    for url in ["http://www.yna.co.kr/a", "https://internal.local/a"] {
        assert!(
            headlines::article(
                &article(url),
                PublicationTime::Known(at(NOW - 60)),
                at(NOW),
                at(NOW)
            )
            .is_none()
        );
    }
}

#[test]
fn disclosure_uses_its_filing_time_and_public_receipt_and_flows_ignore_future_sessions() {
    let receipt =
        domain::ReceiptNo::Dart(domain::DartReceiptNo::try_new("20261125000001").expect("접수"));
    let url = NormalizedUrl::try_new("https://dart.fss.or.kr/dsaf001/main.do?rcpNo=20261125000001")
        .expect("공개 주소");
    let entry = CollectedEntry::Disclosure(domain::Disclosure::new(
        receipt,
        url.clone(),
        UntrustedText::try_new("시설 투자 공시").expect("제목"),
        None,
    ));
    let source = headlines::article(
        &entry,
        PublicationTime::Known(at(NOW - 120)),
        at(NOW - 60),
        at(NOW),
    )
    .expect("공시");
    assert!(source.title.as_untrusted_str().contains("공시 제출"));
    assert_eq!(source.url, Some(url));
    assert_eq!(source.observed_at, at(NOW - 60));
    let prospect = target("123456", KnownMarket::Kr);
    let line = |date, value| application::InvestorFlowToolLine {
        trading_date: at(date),
        foreign_net: Some(
            Money::parse(&NumericInput::try_new(value).expect("금액"), Currency::Krw)
                .expect("원화"),
        ),
        institution_net: None,
        individual_net: None,
        short_selling_ratio: None,
    };
    let flow = application::InvestorFlowToolView {
        symbol: symbol("123456"),
        market: KnownMarket::Kr,
        collected_at: at(NOW),
        lines: vec![line(NOW - 60, "125"), line(NOW + 60, "999")],
    };
    let supply = evidence::flows(&flow, &prospect, at(NOW)).expect("완료된 수급");
    assert!(supply.title.as_untrusted_str().contains("125 원"));
    assert!(!supply.title.as_untrusted_str().contains("999"));
}
