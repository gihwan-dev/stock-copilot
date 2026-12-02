#[cfg(test)]
mod tests {
    use application::{
        MarketOverviewToolView, OverviewItem, OverviewToolLine, OverviewUnit, SessionStatus,
        SessionToolLine, ValueProvenance, market_briefing_facts,
    };
    use domain::{
        BriefingKind, KnownMarket, Nanosecond, NumericInput, OffsetSeconds, Ratio, Timestamp,
        UnixSeconds, UntrustedText,
    };

    fn at() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_795_995_600),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    fn ratio(text: &str) -> Ratio {
        Ratio::parse(&NumericInput::try_new(text).expect("입력")).expect("비율")
    }

    fn line(item: OverviewItem, unit: OverviewUnit, value: &str, change: &str) -> OverviewToolLine {
        OverviewToolLine {
            item,
            unit,
            value: ratio(value),
            change_rate: Some(ratio(change)),
            provenance: match item {
                OverviewItem::Sp500 | OverviewItem::Nasdaq100 => ValueProvenance::Approximate,
                OverviewItem::Kospi
                | OverviewItem::Kosdaq
                | OverviewItem::KrBond3Y
                | OverviewItem::KrBond10Y
                | OverviewItem::UsdKrw
                | OverviewItem::UsTreasury2Y
                | OverviewItem::UsTreasury10Y
                | OverviewItem::CrudeOil
                | OverviewItem::Gold
                | OverviewItem::DollarIndex => ValueProvenance::Official,
            },
            collected_at: at(),
        }
    }

    fn overview() -> MarketOverviewToolView {
        MarketOverviewToolView {
            lines: vec![
                line(
                    OverviewItem::Kospi,
                    OverviewUnit::IndexPoints,
                    "2650.3",
                    "0.0112",
                ),
                line(
                    OverviewItem::KrBond3Y,
                    OverviewUnit::YieldPercent,
                    "2.81",
                    "-0.004",
                ),
                line(OverviewItem::UsdKrw, OverviewUnit::KrwPerUsd, "1385.2", "0"),
                line(
                    OverviewItem::Sp500,
                    OverviewUnit::UsdPrice,
                    "598.4",
                    "-0.0031",
                ),
            ],
            sessions: vec![
                SessionToolLine {
                    market: KnownMarket::Kr,
                    status: SessionStatus::Holiday,
                    collected_at: at(),
                },
                SessionToolLine {
                    market: KnownMarket::Us,
                    status: SessionStatus::Closed,
                    collected_at: at(),
                },
            ],
        }
    }

    fn texts(facts: &[UntrustedText]) -> Vec<&str> {
        facts.iter().map(UntrustedText::as_untrusted_str).collect()
    }

    #[test]
    fn morning_facts_quote_every_market_line_with_units_signs_and_the_etf_marker() {
        let facts = market_briefing_facts(BriefingKind::Morning, &overview());
        assert_eq!(
            texts(&facts),
            vec![
                "시장: 코스피 2650.30 (+1.12%)",
                "시장: 국고채 3년 2.81% (-0.40%)",
                "시장: 원/달러 1385.20원 (0.00%)",
                "시장: 미국 S&P500 $598.40 (-0.31%) [ETF 근사값]",
                "오늘 일정: 한국장 휴장",
                "오늘 일정: 미국장 장 마감",
            ]
        );
    }

    #[test]
    fn pre_us_facts_keep_only_us_lines_and_the_us_session() {
        let facts = market_briefing_facts(BriefingKind::PreUsMarket, &overview());
        assert_eq!(
            texts(&facts),
            vec![
                "시장: 원/달러 1385.20원 (0.00%)",
                "시장: 미국 S&P500 $598.40 (-0.31%) [ETF 근사값]",
                "오늘 일정: 미국장 장 마감",
            ]
        );
        assert_eq!(
            market_briefing_facts(BriefingKind::ClosingReview, &overview()),
            Vec::new()
        );
    }
}
