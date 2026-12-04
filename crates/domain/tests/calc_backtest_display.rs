#[cfg(test)]
mod tests {
    use domain::{
        AdjustmentBasis, BacktestHorizon, BaseProbabilityBacktest, Candle, CandleObservation,
        CandlePeriod, CandleStatus, CandleTime, Currency, InstrumentId, Nanosecond, NumericInput,
        OffsetSeconds, Ohlcv, Price, PriceAdjustment, Quantity, RiskAppetite, Timestamp,
        UnixSeconds,
    };

    fn at(day: usize) -> Timestamp {
        let offset = i64::try_from(day)
            .expect("일")
            .checked_mul(86_400)
            .expect("일");
        Timestamp::from_parts(
            UnixSeconds::new(1_767_225_600_i64.checked_add(offset).expect("시각")),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn price(text: &str) -> Price {
        Price::parse(&NumericInput::try_new(text).expect("입력"), Currency::Usd).expect("가격")
    }

    fn series(values: &[&str]) -> Vec<Candle> {
        values
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let close = price(text);
                Candle::try_new(
                    InstrumentId::try_new("sample").expect("식별자"),
                    CandleTime::try_new(at(index), CandlePeriod::Daily).expect("일봉"),
                    PriceAdjustment::Adjusted(AdjustmentBasis::new(at(10_001))),
                    Ohlcv::try_new(
                        close,
                        close,
                        close,
                        close,
                        Quantity::parse(&NumericInput::try_new("0").expect("입력")).expect("수량"),
                    )
                    .expect("OHLCV"),
                    CandleObservation::new(at(10_001), CandleStatus::Finalized),
                )
                .expect("봉")
            })
            .collect()
    }

    fn alternating(low: &'static str, high: &'static str, count: usize) -> Vec<&'static str> {
        [low, high].into_iter().cycle().take(count).collect()
    }

    fn report(values: &[&str], horizon: BacktestHorizon, appetite: RiskAppetite) -> String {
        BaseProbabilityBacktest::evaluate(&series(values), horizon, appetite)
            .expect("평가")
            .to_string()
    }

    fn lines(text: &str) -> Vec<&str> {
        text.lines().collect()
    }

    fn with_tail(
        low: &'static str,
        high: &'static str,
        tail: &[&'static str],
    ) -> Vec<&'static str> {
        let mut values = alternating(low, high, 61);
        values.extend_from_slice(tail);
        values
    }

    #[test]
    fn report_prints_counts_summary_and_every_reliability_bin() {
        let text = report(
            &with_tail("100", "102", &["100"; 5]),
            BacktestHorizon::FewDays,
            RiskAppetite::Neutral,
        );
        let printed = lines(&text);
        assert_eq!(printed.len(), 13);
        assert_eq!(printed.first(), Some(&"days=5 appetite=neutral"));
        assert_eq!(
            printed.get(1),
            Some(&"evaluated=1 skipped=0 hit=0 stop=0 ambiguous=0 expired=1")
        );
        assert_eq!(
            printed.get(2),
            Some(
                &"mean_p0=0.275254982545797068867837254 hit_rate=0 brier=0.0757653054162870490316330478 fixed_third_brier=0.1111111111111111111111111111 expanding_brier=0.1111111111111111111111111111"
            )
        );
        assert_eq!(
            printed.get(3),
            Some(&"bin=[0.2,0.22) count=0 mean_p0=- hit_rate=-")
        );
        assert_eq!(
            printed.get(6),
            Some(&"bin=[0.26,0.28) count=1 mean_p0=0.275254982545797068867837254 hit_rate=0")
        );
        assert_eq!(
            printed.get(12),
            Some(&"bin=[0.38,0.4] count=0 mean_p0=- hit_rate=-")
        );
        assert_eq!(
            printed
                .iter()
                .filter(|line| line.ends_with(") count=0 mean_p0=- hit_rate=-"))
                .count(),
            8
        );
    }

    #[test]
    fn report_names_each_appetite_and_falls_back_when_every_window_is_skipped() {
        let tail = ["100"; 5];
        let conservative = report(
            &with_tail("100", "102", &tail),
            BacktestHorizon::FewDays,
            RiskAppetite::Conservative,
        );
        assert_eq!(
            lines(&conservative).first(),
            Some(&"days=5 appetite=conservative")
        );
        assert!(
            conservative.contains(
                "bin=[0.3,0.32) count=1 mean_p0=0.3165867999177913849190593547 hit_rate=0"
            )
        );
        let aggressive = report(
            &with_tail("100", "102", &tail),
            BacktestHorizon::FewDays,
            RiskAppetite::Aggressive,
        );
        assert_eq!(
            lines(&aggressive).first(),
            Some(&"days=5 appetite=aggressive")
        );
        assert!(
            aggressive.contains(
                "bin=[0.2,0.22) count=1 mean_p0=0.2195245890911639590736470477 hit_rate=0"
            )
        );
        let skipped = report(
            &with_tail("100", "190", &tail),
            BacktestHorizon::FewDays,
            RiskAppetite::Aggressive,
        );
        let printed = lines(&skipped);
        assert_eq!(
            printed.get(1),
            Some(&"evaluated=0 skipped=1 hit=0 stop=0 ambiguous=0 expired=0")
        );
        assert_eq!(printed.get(2), Some(&"summary=none"));
        assert_eq!(
            printed
                .iter()
                .filter(|line| line.ends_with("count=0 mean_p0=- hit_rate=-"))
                .count(),
            10
        );
    }

    #[test]
    fn report_counts_hits_and_stops_and_prints_whole_number_rates() {
        let hit = report(
            &with_tail("100", "102", &["110", "100", "100", "100", "100"]),
            BacktestHorizon::FewDays,
            RiskAppetite::Neutral,
        );
        assert_eq!(
            lines(&hit).get(1),
            Some(&"evaluated=1 skipped=0 hit=1 stop=0 ambiguous=0 expired=0")
        );
        assert!(hit.contains(" hit_rate=1 brier="));
        assert!(hit.contains("count=1 mean_p0=0.275254982545797068867837254 hit_rate=1"));
        let stop = report(
            &with_tail("100", "102", &["90", "100", "100", "100", "100"]),
            BacktestHorizon::FewDays,
            RiskAppetite::Neutral,
        );
        assert_eq!(
            lines(&stop).get(1),
            Some(&"evaluated=1 skipped=0 hit=0 stop=1 ambiguous=0 expired=0")
        );
        let longer = report(
            &with_tail("100", "102", &["100"; 40]),
            BacktestHorizon::WeeksToMonths,
            RiskAppetite::Neutral,
        );
        assert_eq!(lines(&longer).first(), Some(&"days=40 appetite=neutral"));
        let longest = report(
            &with_tail("100", "102", &["100"; 126]),
            BacktestHorizon::HalfYearOrMore,
            RiskAppetite::Neutral,
        );
        assert_eq!(lines(&longest).first(), Some(&"days=126 appetite=neutral"));
    }

    #[derive(Debug)]
    struct FailingWriter {
        accepted: usize,
    }

    impl std::fmt::Write for FailingWriter {
        fn write_str(&mut self, _text: &str) -> std::fmt::Result {
            match self.accepted.checked_sub(1) {
                Some(left) => {
                    self.accepted = left;
                    Ok(())
                }
                None => Err(std::fmt::Error),
            }
        }
    }

    fn first_complete_write(report: &BaseProbabilityBacktest) -> usize {
        (0..10_000)
            .find(|accepted| {
                let mut writer = FailingWriter {
                    accepted: *accepted,
                };
                std::fmt::write(&mut writer, format_args!("{report}")).is_ok()
            })
            .expect("유한한 출력")
    }

    #[test]
    fn a_failing_writer_stops_the_report_at_every_piece() {
        for (low, high) in [("100", "102"), ("100", "190")] {
            let report = BaseProbabilityBacktest::evaluate(
                &series(&with_tail(low, high, &["100"; 5])),
                BacktestHorizon::FewDays,
                RiskAppetite::Aggressive,
            )
            .expect("평가");
            let needed = first_complete_write(&report);
            assert!(needed > 40, "{needed}");
            for accepted in 0..needed {
                let mut writer = FailingWriter { accepted };
                assert_eq!(
                    std::fmt::write(&mut writer, format_args!("{report}")),
                    Err(std::fmt::Error),
                    "{accepted}"
                );
            }
        }
    }
}
