#[cfg(test)]
mod tests {
    use domain::{
        CollectedItem, DisclosureSource, InformationSource, NewsItem, NewsSource, NormalizedUrl,
        UntrustedText,
    };

    fn url() -> NormalizedUrl {
        NormalizedUrl::try_new("https://www.yna.co.kr/view/AKR1").expect("주소")
    }

    fn title() -> UntrustedText {
        UntrustedText::try_new("제목").expect("제목")
    }

    #[test]
    fn only_news_sources_name_a_news_outlet() {
        let news = NewsItem::new(NewsSource::Yonhap, url(), title(), None);
        assert_eq!(
            news.collected().source().news_source(),
            Some(&NewsSource::Yonhap)
        );
        assert_eq!(
            CollectedItem::from_web(url(), title(), None)
                .source()
                .news_source(),
            None
        );
        assert_eq!(
            InformationSource::Disclosure(DisclosureSource::Dart).news_source(),
            None
        );
    }
}
