#[cfg(test)]
mod tests {
    use application::PublicationTime;
    use domain::{OffsetSeconds, UnixSeconds};
    use sources::{parse_feed, parse_feed_timestamp};

    const MK_FEED: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>매일경제 : 증권</title><link>https://www.mk.co.kr/</link><item><title><![CDATA[가상 종목 장중 반등에 코스피 강보합]]></title><link>https://www.mk.co.kr/news/stock/99990001</link><description><![CDATA[가상 요약 문장]]></description><pubDate>Wed, 16 Dec 2026 17:03:59 +09:00</pubDate></item></channel></rss>";

    const DEC_16_08_03_59_UTC: i64 = 1_797_408_239;
    const KST: i32 = 32_400;
    const LOCAL_17_03_59_AS_UTC: i64 = 1_797_440_639;

    fn known(raw: &str) -> (UnixSeconds, OffsetSeconds) {
        match parse_feed_timestamp(raw) {
            PublicationTime::Known(at) => (at.utc_seconds(), at.offset_seconds()),
            PublicationTime::NotProvided => panic!("expected a time for {raw}"),
        }
    }

    fn at(utc: i64, offset: i32) -> (UnixSeconds, OffsetSeconds) {
        (UnixSeconds::new(utc), OffsetSeconds::new(offset))
    }

    #[test]
    fn maekyung_item_with_colon_offset_keeps_its_time() {
        let items = parse_feed(MK_FEED.as_bytes()).expect("feed");
        assert_eq!(items.len(), 1);
        let PublicationTime::Known(published) = items[0].published_at else {
            panic!("expected a publication time");
        };
        assert_eq!(
            published.utc_seconds(),
            UnixSeconds::new(DEC_16_08_03_59_UTC)
        );
        assert_eq!(published.offset_seconds(), OffsetSeconds::new(KST));
    }

    #[test]
    fn rfc2822_colon_offsets_are_read_with_their_sign() {
        assert_eq!(
            known("Wed, 16 Dec 2026 17:03:59 +09:00"),
            at(DEC_16_08_03_59_UTC, KST)
        );
        assert_eq!(
            known("Wed, 16 Dec 2026 03:03:59 -05:00"),
            at(DEC_16_08_03_59_UTC, -18_000)
        );
        assert_eq!(
            known("Wed, 16 Dec 2026 08:03:59 +00:00"),
            at(DEC_16_08_03_59_UTC, 0)
        );
        assert_eq!(
            known("Wed, 16 Dec 2026 04:33:59 -03:30"),
            at(DEC_16_08_03_59_UTC, -12_600)
        );
        assert_eq!(
            known("  Wed,  16 Dec 2026\t17:03:59   +09:00  "),
            at(DEC_16_08_03_59_UTC, KST)
        );
    }

    #[test]
    fn forms_that_already_worked_keep_their_meaning() {
        assert_eq!(
            known("Wed, 16 Dec 2026 17:03:59 +0900"),
            at(DEC_16_08_03_59_UTC, KST)
        );
        assert_eq!(
            known("Wed, 16 Dec 2026 08:03:59 GMT"),
            at(DEC_16_08_03_59_UTC, 0)
        );
        assert_eq!(
            known("Wed, 16 Dec 2026 17:03:59 KST"),
            at(DEC_16_08_03_59_UTC, KST)
        );
        assert_eq!(
            known("2026-12-16T17:03:59+09:00"),
            at(DEC_16_08_03_59_UTC, KST)
        );
        assert_eq!(known("2026-12-16 17:03:59"), at(DEC_16_08_03_59_UTC, KST));
        assert_eq!(
            known("2026-12-16 17:03:59 +09:00"),
            at(DEC_16_08_03_59_UTC, KST)
        );
        assert_eq!(
            known("2026-12-16 08:03:59 +00:00"),
            at(DEC_16_08_03_59_UTC, 0)
        );
        assert_eq!(
            known("Wed, 16 Dec 2026 03:03:59 EST"),
            at(DEC_16_08_03_59_UTC, -18_000)
        );
        assert_eq!(
            known("Wed, 16 Dec 2026 04:03:59 EDT"),
            at(DEC_16_08_03_59_UTC, -14_400)
        );
        assert_eq!(
            known("Wed, 16 Dec 2026 08:03:59 UTC"),
            at(DEC_16_08_03_59_UTC, 0)
        );
        assert_eq!(known("2026-12-16T08:03:59Z"), at(DEC_16_08_03_59_UTC, 0));
        assert_eq!(known("2026-12-16 08:03:59Z"), at(DEC_16_08_03_59_UTC, 0));
        assert_eq!(known("2026.12.16 17:03:59"), at(DEC_16_08_03_59_UTC, KST));
        assert_eq!(known("2026/12/16 17:03:59"), at(DEC_16_08_03_59_UTC, KST));
    }

    #[test]
    fn colon_offset_bounds_read_like_the_compact_form() {
        for (colon, compact, offset) in [
            ("+14:00", "+1400", 50_400_i32),
            ("-12:00", "-1200", -43_200_i32),
            ("+23:59", "+2359", 86_340_i32),
            ("-23:59", "-2359", -86_340_i32),
            ("-00:00", "-0000", 0_i32),
        ] {
            let expected = at(
                LOCAL_17_03_59_AS_UTC
                    .checked_sub(i64::from(offset))
                    .expect("utc"),
                offset,
            );
            assert_eq!(
                known(&format!("Wed, 16 Dec 2026 17:03:59 {colon}")),
                expected,
                "{colon}"
            );
            assert_eq!(
                known(&format!("Wed, 16 Dec 2026 17:03:59 {compact}")),
                expected,
                "{compact}"
            );
        }
        for raw in [
            "Wed, 16 Dec 2026 17:03:59 +24:00",
            "Wed, 16 Dec 2026 17:03:59 +2400",
        ] {
            assert_eq!(
                parse_feed_timestamp(raw),
                PublicationTime::NotProvided,
                "{raw}"
            );
        }
    }

    #[test]
    fn parenthesized_comment_after_colon_offset_is_not_read_yet() {
        assert_eq!(
            parse_feed_timestamp("Wed, 16 Dec 2026 17:03:59 +09:00(KST)"),
            PublicationTime::NotProvided
        );
    }

    #[test]
    fn malformed_colon_offsets_stay_without_time() {
        for raw in [
            "Wed, 16 Dec 2026 17:03:59 +9:00",
            "Wed, 16 Dec 2026 17:03:59 +09:60",
            "Wed, 16 Dec 2026 17:03:59 +0900:00",
            "Wed, 16 Dec 2026 17:03:59 +0:900",
            "Wed, 16 Dec 2026 17:03:59 +090:0",
            "Wed, 16 Dec 2026 17:03:59 +09:000",
            "Wed, 16 Dec 2026 17:03:59 +0a:00",
            "Wed, 16 Dec 2026 17:03:59 09:00",
            "Wed, 16 Dec 2026 17:03:59 +09:00 KST",
            "Wed, 16 Dec 2026 17:03:59 ±09:00",
            "+09:00",
        ] {
            assert_eq!(
                parse_feed_timestamp(raw),
                PublicationTime::NotProvided,
                "{raw}"
            );
        }
    }
}
