use super::{JournalSymbol, JournalSymbolBook};
use crate::{DisplayInstrumentName, JournalText, KnownMarket, Symbol};

fn listed(market: KnownMarket, symbol: &str, name: &str) -> JournalSymbol {
    JournalSymbol {
        market,
        symbol: Symbol::try_new(symbol).expect("코드"),
        name: DisplayInstrumentName::try_new(name).expect("이름"),
    }
}

fn book() -> JournalSymbolBook {
    JournalSymbolBook::new(vec![
        listed(KnownMarket::Kr, "005930", "삼성전자"),
        listed(KnownMarket::Kr, "005935", "삼성전자우"),
        listed(KnownMarket::Kr, "000660", "SK하이닉스"),
        listed(KnownMarket::Kr, "069500", "KODEX 200"),
        listed(KnownMarket::Kr, "0001A0", "가나다라"),
        listed(KnownMarket::Kr, "001680", "대상"),
        listed(KnownMarket::Us, "AAPL", "애플"),
        listed(KnownMarket::Us, "AI", "씨쓰리에이아이"),
        listed(KnownMarket::Us, "V", "비"),
    ])
}

fn linked(text: &str) -> Vec<String> {
    book()
        .links(&JournalText::try_new(text).expect("글"))
        .into_iter()
        .map(|symbol| symbol.symbol.as_str().to_owned())
        .collect()
}

#[test]
fn names_link_at_word_start_with_trailing_particles() {
    assert_eq!(linked("삼성전자를 더 살까 고민했다."), ["005930"]);
    assert_eq!(
        linked("오늘 sk하이닉스가 올랐고 애플은 내렸다"),
        ["000660", "AAPL"]
    );
    assert_eq!(linked("반삼성전자 정서"), Vec::<String>::new());
}

#[test]
fn the_longest_name_at_a_position_wins_and_repeats_collapse() {
    assert_eq!(linked("삼성전자우 비중, 삼성전자우 다시"), ["005935"]);
    assert_eq!(linked("삼성전자와 삼성전자우"), ["005930", "005935"]);
}

#[test]
fn codes_link_only_as_whole_six_character_kr_tokens() {
    assert_eq!(linked("005930 보유, 0001a0 관심"), ["005930", "0001A0"]);
    assert_eq!(linked("1005930 과 0059301 은 아니다"), Vec::<String>::new());
    assert_eq!(linked("주문번호 123456"), Vec::<String>::new());
}

#[test]
fn ascii_ending_names_need_an_ascii_boundary_and_us_tickers_never_link() {
    assert_eq!(linked("KODEX 2000 은 다른 말"), Vec::<String>::new());
    assert_eq!(linked("KODEX 200을 모은다"), ["069500"]);
    assert_eq!(linked("AI 테마와 AAPL 그리고 V"), Vec::<String>::new());
    assert_eq!(linked("비가 온다"), Vec::<String>::new());
}

#[test]
fn links_follow_first_appearance_and_stop_at_ten() {
    let many: Vec<JournalSymbol> = (0_u32..12)
        .map(|index| {
            listed(
                KnownMarket::Kr,
                &format!("{:06}", 100_000 + index),
                &format!("종목{index:02}"),
            )
        })
        .collect();
    let text: Vec<String> = (0_u32..12)
        .rev()
        .map(|index| format!("종목{index:02}"))
        .collect();
    let found =
        JournalSymbolBook::new(many).links(&JournalText::try_new(&text.join(" ")).expect("글"));
    assert_eq!(found.len(), 10);
    assert_eq!(
        found.first().map(|symbol| symbol.symbol.as_str()),
        Some("100011")
    );
}

#[test]
fn common_two_character_names_are_a_known_false_link() {
    assert_eq!(linked("투자 대상이 많다"), ["001680"]);
}

#[test]
fn two_hangul_names_link_only_before_a_particle_or_a_non_hangul_letter() {
    assert_eq!(linked("대상을 샀다"), ["001680"]);
    assert_eq!(linked("대상, 그리고 대상."), ["001680"]);
    assert_eq!(linked("대상 지분"), ["001680"]);
    assert_eq!(
        linked("검토 대상자 명단과 대상지 목록"),
        Vec::<String>::new()
    );
    assert_eq!(linked("애플리케이션을 고쳤다"), Vec::<String>::new());
    assert_eq!(linked("애플은 내렸다"), ["AAPL"]);
    assert_eq!(linked("애플"), ["AAPL"]);
}

#[test]
fn a_name_shared_by_two_listings_links_the_smaller_code_whatever_the_order() {
    let later_first = JournalSymbolBook::new(vec![
        listed(KnownMarket::Kr, "200000", "같은이름"),
        listed(KnownMarket::Kr, "100000", "같은이름"),
    ]);
    let earlier_first = JournalSymbolBook::new(vec![
        listed(KnownMarket::Kr, "100000", "같은이름"),
        listed(KnownMarket::Kr, "200000", "같은이름"),
    ]);
    let text = JournalText::try_new("같은이름을 본다").expect("글");
    for book in [later_first, earlier_first] {
        let found: Vec<String> = book
            .links(&text)
            .into_iter()
            .map(|symbol| symbol.symbol.as_str().to_owned())
            .collect();
        assert_eq!(found, ["100000"]);
    }
}

#[test]
fn text_that_ends_before_a_longer_name_does_not_link() {
    assert_eq!(linked("오늘은 삼성"), Vec::<String>::new());
    assert_eq!(linked("kodex 20"), Vec::<String>::new());
}
