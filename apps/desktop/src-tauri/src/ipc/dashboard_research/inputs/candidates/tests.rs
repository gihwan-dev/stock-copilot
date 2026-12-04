use super::{both_markets, choice, evidence, headlines, ranked, readings};
use super::{pool, pool_tests};
use crate::holdings_link::InstrumentDirectory;
use application::{
    CandlePriceBasis, CandleToolLine, CandlesToolView, CollectedEntry, MarketToolError,
    PricedCandlesView, PublicationTime, RankingToolKind, RankingToolLine, RankingsToolView,
};
use application::{DiscoveryLists, TrackedInstrument};
use domain::{
    Currency, DisplayInstrumentName, KnownMarket, Money, Nanosecond, NewsItem, NewsSource,
    NormalizedUrl, NumericInput, OffsetSeconds, Symbol, Timestamp, UnixSeconds, UntrustedText,
};
use domain::{
    DiscoveryInput, DiscoveryQuota, DiscoverySource, EvidenceKind, RankingKind,
    select_discovery_candidates,
};
use std::collections::BTreeSet;
use std::sync::{Arc, mpsc};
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
fn list(tickers: &[&str], market: KnownMarket) -> RankingsToolView {
    RankingsToolView {
        market,
        kind: RankingToolKind::TradingAmount,
        collected_at: at(NOW),
        lines: tickers
            .iter()
            .map(|ticker| RankingToolLine {
                symbol: symbol(ticker),
                name: DisplayInstrumentName::try_new(ticker).expect("종목명"),
                metric: Some(money("900")),
                change_rate: None,
                price: None,
            })
            .collect(),
    }
}
fn tracked(ticker: &str, market: KnownMarket) -> TrackedInstrument {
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

fn pooled(
    lists: &pool::Lists<'_>,
    directory: &InstrumentDirectory,
    skip: &BTreeSet<Symbol>,
) -> Result<BTreeSet<(Symbol, KnownMarket)>, ()> {
    let records = headlines::Archive {
        items: Vec::new(),
        settings: None,
        failed: false,
    };
    tauri::async_runtime::block_on(ranked(lists, &records, directory, skip, at(NOW))).map(
        |entrants| {
            entrants
                .into_iter()
                .map(|entrant| (entrant.target.symbol, entrant.target.market))
                .collect()
        },
    )
}
fn budgeted(tickers: &[&str], skip: &BTreeSet<Symbol>) -> Vec<Symbol> {
    let inputs = list(tickers, KnownMarket::Us)
        .lines
        .into_iter()
        .map(|line| DiscoveryInput {
            symbol: line.symbol,
            source: DiscoverySource::Ranking(RankingKind::MarketTradingAmount),
            market_cap: None,
        })
        .collect::<Vec<_>>();
    let mut chosen =
        select_discovery_candidates(&inputs, skip, DiscoveryQuota::DEFAULT, pool::seed(at(NOW)))
            .iter()
            .map(|candidate| candidate.symbol().clone())
            .collect::<Vec<_>>();
    chosen.sort();
    chosen
}

#[test]
fn independent_market_failure_excludes_held_and_preserves_rank_budget() {
    let held = BTreeSet::from([symbol("HOLD"), symbol("000005")]);
    let (sender, _asked) = mpsc::channel();
    let lists = pool::Lists {
        source: Some(Arc::new(pool_tests::Feed { asked: sender })),
        sectors: None,
    };
    let open = tauri::async_runtime::block_on(lists.rankings()).expect("한 시장 순위");
    assert_eq!(open.len(), 2);
    assert!(open.iter().all(|found| found.market() == KnownMarket::Kr));
    let directory = pool_tests::directory();
    let skip = pool::skipped(&held, BTreeSet::new(), &directory);
    assert_eq!(
        pooled(&lists, &directory, &skip),
        Ok(BTreeSet::from([
            (symbol("000001"), KnownMarket::Kr),
            (symbol("000006"), KnownMarket::Kr),
        ]))
    );
    assert_eq!(
        pooled(&lists, &InstrumentDirectory::default(), &skip),
        Err(())
    );
    let shut = pool::Lists {
        source: None,
        sectors: None,
    };
    assert_eq!(pooled(&shut, &directory, &skip), Err(()));
    let down = FixedMarketToolReads::default().failing_with(MarketToolError::Unavailable);
    for market in both_markets() {
        let (rows, failed) = tauri::async_runtime::block_on(readings(
            &down,
            &tracked("NEW", market),
            &SteppedClock::new(at(NOW)),
        ));
        assert!(failed);
        assert_eq!(rows, Vec::new());
    }
    assert_eq!(
        budgeted(&["HOLD", "HOLD", "NEW", "NEW", "OTHER", "EXTRA"], &skip),
        vec![symbol("EXTRA"), symbol("NEW"), symbol("OTHER")]
    );
    let capped = budgeted(&["HOLD", "NEW", "OTHER", "EXTRA", "LAST"], &skip);
    assert_eq!(capped.len(), 3);
    assert!(!capped.contains(&symbol("HOLD")));
    assert_eq!(budgeted(&[], &skip), Vec::new());
    assert_eq!(budgeted(&["HOLD", "HOLD"], &skip), Vec::new());
}

#[test]
fn live_candles_support_an_unheld_candidate_with_no_stored_articles() {
    let candidate = tracked("NEW", KnownMarket::Us);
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
    let (rows, failed) =
        tauri::async_runtime::block_on(readings(&market, &candidate, &SteppedClock::new(at(NOW))));
    assert!(!failed);
    assert_eq!(rows.len(), 1);
    let row = rows.first().expect("시세 근거");
    assert_eq!(row.kind, EvidenceKind::Quote);
    let text = row.source.title.as_untrusted_str();
    assert!(text.contains("100 달러") && text.contains("112 달러") && text.contains("수정"));
    assert!(!text.contains("999"));
    assert_eq!(choice(&rows), None);
}

#[test]
fn ranking_alone_and_another_symbols_or_future_bars_are_not_confirmation() {
    let prospect = tracked("NEW", KnownMarket::Us);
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
    assert_eq!(choice(&[]), None);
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
    let prospect = tracked("123456", KnownMarket::Kr);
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
