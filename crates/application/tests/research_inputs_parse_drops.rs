#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::sync::RwLock;
    use std::task::{Context, Poll, Waker};

    use application::{
        CollectedCount, DataAvailability, DiagnosticEvent, DiagnosticText, DiagnosticsSink,
        FinancialFact, FinancialLine, FinancialSource, FinancialStatement, FinancialUnit,
        Fundamentals, FundamentalsReading, InformationError, MacroFact, MacroFactorReading,
        MacroObservation, MacroSeries, MacroSeriesId, MacroSource, MacroUnit, MetricValue,
        ParseDropDiagnosis, ParseDropReason, ParseDropSource, ParseDropStage,
        read_annual_fundamentals_with_diagnostics, read_macro_factors_with_diagnostics,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, Currency, DataSource, DayNumber,
        MonthNumber, Nanosecond, OffsetSeconds, Symbol, Timestamp, UnixSeconds, UntrustedText,
    };

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut pinned = Box::pin(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("즉시 완료"),
        }
    }

    fn now() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_796_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn amt(raw: &str) -> Amount {
        Amount::parse(&AmountInput::new(raw)).expect("금액")
    }

    #[derive(Default)]
    struct CaptureSink(RwLock<Vec<ParseDropDiagnosis>>);

    impl CaptureSink {
        fn drops(&self) -> Vec<ParseDropDiagnosis> {
            self.0.read().expect("잠금").clone()
        }
    }

    impl DiagnosticsSink for CaptureSink {
        fn record(&self, event: &DiagnosticEvent) {
            if let DiagnosticEvent::ParseDrop(diagnosis) = event {
                self.0.write().expect("잠금").push(diagnosis.clone());
            }
        }
    }

    struct ScriptedMacro(BTreeMap<String, DataAvailability<Vec<MacroObservation>>>);

    impl MacroSeries for ScriptedMacro {
        fn daily_values(
            &self,
            series: &MacroSeriesId,
            _from: CalendarDate,
            _through: CalendarDate,
        ) -> impl Future<Output = Result<DataAvailability<Vec<MacroObservation>>, InformationError>> + Send
        {
            let reply = self
                .0
                .get(series.as_str())
                .cloned()
                .unwrap_or(DataAvailability::NoData);
            std::future::ready(Ok(reply))
        }
    }

    fn macro_obs(day: u8, raw: &str) -> MacroObservation {
        MacroObservation::new(
            MacroSeriesId::try_new("UST_10Y").expect("시리즈"),
            MacroFact::new(
                MetricValue::new(amt(raw)),
                MacroUnit::IndexPoints,
                date(2025, 11, day),
                MacroSource::UsTreasury,
            ),
        )
    }

    fn statement_lines(
        symbol: &Symbol,
        period_end: CalendarDate,
        currency: Currency,
        source: FinancialSource,
        rows: &[(&str, &str)],
    ) -> FinancialStatement {
        let lines = rows
            .iter()
            .map(|(label, value)| {
                FinancialLine::new(
                    UntrustedText::try_new(label).expect("라벨"),
                    FinancialFact::new(
                        MetricValue::new(amt(value)),
                        FinancialUnit::Currency(currency),
                        period_end,
                        source,
                    ),
                )
            })
            .collect();
        FinancialStatement::new(symbol.clone(), period_end, lines)
    }

    fn complete_rows(treasury: Option<&str>) -> Vec<(&'static str, &str)> {
        let mut rows = vec![
            ("BS: 자산총계", "900"),
            ("BS: 자본총계", "500"),
            ("BS: 현금및현금성자산", "100"),
            ("IS: 매출액", "1000"),
            ("IS: 영업이익", "120"),
            ("IS: 당기순이익", "90"),
            ("CF: 영업활동현금흐름", "150"),
        ];
        if let Some(value) = treasury {
            rows.push(("BS: TreasuryStock", value));
        }
        rows
    }

    struct ScriptedFundamentals {
        statements: BTreeMap<i32, DataAvailability<Vec<FinancialStatement>>>,
        share_unit: FinancialUnit,
        share_source: FinancialSource,
    }

    impl Fundamentals for ScriptedFundamentals {
        fn statements(
            &self,
            _symbol: &Symbol,
            period_end: CalendarDate,
        ) -> impl Future<
            Output = Result<DataAvailability<Vec<FinancialStatement>>, InformationError>,
        > + Send {
            let year = *period_end.year().as_i32();
            let reply = self
                .statements
                .get(&year)
                .cloned()
                .unwrap_or(DataAvailability::NoData);
            std::future::ready(Ok(reply))
        }

        fn share_count(
            &self,
            _symbol: &Symbol,
            period_end: CalendarDate,
        ) -> impl Future<Output = Result<DataAvailability<FinancialFact>, InformationError>> + Send
        {
            std::future::ready(Ok(DataAvailability::Available(FinancialFact::new(
                MetricValue::new(amt("1000")),
                self.share_unit,
                period_end,
                self.share_source,
            ))))
        }
    }

    #[test]
    fn parse_drop_source_wraps_data_source_and_preserves_distinct_variants() {
        assert_eq!(
            ParseDropSource::from_data_source(DataSource::DartFundamentals),
            ParseDropSource::DataSource(DataSource::DartFundamentals)
        );
        assert_ne!(ParseDropSource::TossBroker, ParseDropSource::AiAnalysis);
        assert_ne!(
            ParseDropSource::TossBroker,
            ParseDropSource::from_data_source(DataSource::KindCorpList)
        );
    }

    #[test]
    fn macro_factors_emit_parse_drops_for_short_series_and_stay_quiet_on_empty_observations() {
        let short = vec![macro_obs(1, "4.10"), macro_obs(2, "4.20")];
        let series = ScriptedMacro(BTreeMap::from([
            (
                String::from("UST_10Y"),
                DataAvailability::Available(short.clone()),
            ),
            (String::from("DEXKOUS"), DataAvailability::Available(short)),
            (
                String::from("DCOILWTICO"),
                DataAvailability::Available(Vec::new()),
            ),
            (String::from("VIXCLS"), DataAvailability::NoData),
        ]));
        let sink = CaptureSink::default();
        let reading = block_on(read_macro_factors_with_diagnostics(
            &series,
            now(),
            Some(&sink),
        ));
        assert_eq!(reading, MacroFactorReading::Unavailable);
        let drops = sink.drops();
        assert_eq!(drops.len(), 2_usize);
        assert_eq!(
            drops[0],
            ParseDropDiagnosis {
                source: ParseDropSource::from_data_source(DataSource::UsTreasury),
                stage: ParseDropStage::ResearchInputs,
                reason: ParseDropReason::MissingRequiredField,
                dropped: CollectedCount::new(2_u32),
                kept: CollectedCount::new(0_u32),
                detail: DiagnosticText::new("macro-series-insufficient-for-zscore"),
            }
        );
        assert_eq!(
            drops[1],
            ParseDropDiagnosis {
                source: ParseDropSource::from_data_source(DataSource::Fred),
                stage: ParseDropStage::ResearchInputs,
                reason: ParseDropReason::MissingRequiredField,
                dropped: CollectedCount::new(2_u32),
                kept: CollectedCount::new(0_u32),
                detail: DiagnosticText::new("macro-series-insufficient-for-zscore"),
            }
        );
    }

    #[test]
    fn annual_fundamentals_emits_zero_drops_on_empty_statements_and_passes_treasury_stock_abs() {
        let symbol = Symbol::try_new("AAPL").expect("심볼");
        let empty = ScriptedFundamentals {
            statements: BTreeMap::from([
                (
                    2025_i32,
                    DataAvailability::Available(vec![FinancialStatement::new(
                        symbol.clone(),
                        date(2025, 12, 31),
                        Vec::new(),
                    )]),
                ),
                (2024_i32, DataAvailability::Available(Vec::new())),
            ]),
            share_unit: FinancialUnit::Count,
            share_source: FinancialSource::SecEdgar,
        };
        let sink = CaptureSink::default();
        assert_eq!(
            block_on(read_annual_fundamentals_with_diagnostics(
                &empty,
                &symbol,
                now(),
                Some(&sink),
            )),
            FundamentalsReading::NoData
        );
        assert_eq!(sink.drops().len(), 0_usize);

        let ready_source = ScriptedFundamentals {
            statements: BTreeMap::from([
                (
                    2025_i32,
                    DataAvailability::Available(vec![statement_lines(
                        &symbol,
                        date(2025, 12, 31),
                        Currency::Usd,
                        FinancialSource::SecEdgar,
                        &complete_rows(Some("-75000000000")),
                    )]),
                ),
                (
                    2024_i32,
                    DataAvailability::Available(vec![statement_lines(
                        &symbol,
                        date(2024, 12, 31),
                        Currency::Usd,
                        FinancialSource::SecEdgar,
                        &complete_rows(None),
                    )]),
                ),
            ]),
            share_unit: FinancialUnit::Count,
            share_source: FinancialSource::SecEdgar,
        };
        let FundamentalsReading::Ready(annual) = block_on(
            read_annual_fundamentals_with_diagnostics(&ready_source, &symbol, now(), Some(&sink)),
        ) else {
            panic!("정상 연간 재무 기대");
        };
        assert_eq!(annual.treasury_stock_abs, Some(amt("75000000000")));
        assert_eq!(sink.drops().len(), 0_usize);
    }

    #[test]
    fn annual_fundamentals_emits_unmapped_drop_for_unusable_latest_statement() {
        let symbol = Symbol::try_new("005930").expect("심볼");
        let unmapped_latest = ScriptedFundamentals {
            statements: BTreeMap::from([(
                2025_i32,
                DataAvailability::Available(vec![statement_lines(
                    &symbol,
                    date(2025, 12, 31),
                    Currency::Krw,
                    FinancialSource::Dart,
                    &[("BS: 미등록계정", "100")],
                )]),
            )]),
            share_unit: FinancialUnit::Count,
            share_source: FinancialSource::Dart,
        };
        let sink = CaptureSink::default();
        assert_eq!(
            block_on(read_annual_fundamentals_with_diagnostics(
                &unmapped_latest,
                &symbol,
                now(),
                Some(&sink),
            )),
            FundamentalsReading::NoData
        );
        assert_eq!(
            sink.drops(),
            vec![ParseDropDiagnosis {
                source: ParseDropSource::from_data_source(DataSource::DartFundamentals),
                stage: ParseDropStage::ResearchInputs,
                reason: ParseDropReason::UnmappedAccountLabel,
                dropped: CollectedCount::new(1_u32),
                kept: CollectedCount::new(0_u32),
                detail: DiagnosticText::new("annual-statements-missing-core-accounts"),
            }]
        );
    }

    #[test]
    fn annual_fundamentals_emits_unmapped_drop_for_unusable_prior_statement() {
        let symbol = Symbol::try_new("005930").expect("심볼");
        let unmapped_prior = ScriptedFundamentals {
            statements: BTreeMap::from([
                (
                    2025_i32,
                    DataAvailability::Available(vec![statement_lines(
                        &symbol,
                        date(2025, 12, 31),
                        Currency::Krw,
                        FinancialSource::Dart,
                        &complete_rows(None),
                    )]),
                ),
                (
                    2024_i32,
                    DataAvailability::Available(vec![statement_lines(
                        &symbol,
                        date(2024, 12, 31),
                        Currency::Krw,
                        FinancialSource::Dart,
                        &[("BS: 미등록계정", "100")],
                    )]),
                ),
            ]),
            share_unit: FinancialUnit::Count,
            share_source: FinancialSource::Dart,
        };
        let prior_sink = CaptureSink::default();
        assert_eq!(
            block_on(read_annual_fundamentals_with_diagnostics(
                &unmapped_prior,
                &symbol,
                now(),
                Some(&prior_sink),
            )),
            FundamentalsReading::NoData
        );
        assert_eq!(
            prior_sink.drops()[0],
            ParseDropDiagnosis {
                source: ParseDropSource::from_data_source(DataSource::DartFundamentals),
                stage: ParseDropStage::ResearchInputs,
                reason: ParseDropReason::UnmappedAccountLabel,
                dropped: CollectedCount::new(1_u32),
                kept: CollectedCount::new(0_u32),
                detail: DiagnosticText::new("annual-statements-unusable"),
            }
        );
    }

    #[test]
    fn annual_fundamentals_emits_currency_mismatch_drop_for_prior_year() {
        let symbol = Symbol::try_new("005930").expect("심볼");
        let currency_mismatch_prior = ScriptedFundamentals {
            statements: BTreeMap::from([
                (
                    2025_i32,
                    DataAvailability::Available(vec![statement_lines(
                        &symbol,
                        date(2025, 12, 31),
                        Currency::Krw,
                        FinancialSource::Dart,
                        &complete_rows(None),
                    )]),
                ),
                (
                    2024_i32,
                    DataAvailability::Available(vec![statement_lines(
                        &symbol,
                        date(2024, 12, 31),
                        Currency::Usd,
                        FinancialSource::SecEdgar,
                        &complete_rows(None),
                    )]),
                ),
            ]),
            share_unit: FinancialUnit::Count,
            share_source: FinancialSource::Dart,
        };
        let mismatch_sink = CaptureSink::default();
        assert_eq!(
            block_on(read_annual_fundamentals_with_diagnostics(
                &currency_mismatch_prior,
                &symbol,
                now(),
                Some(&mismatch_sink),
            )),
            FundamentalsReading::NoData
        );
        assert_eq!(
            mismatch_sink.drops(),
            vec![ParseDropDiagnosis {
                source: ParseDropSource::from_data_source(DataSource::SecEdgar),
                stage: ParseDropStage::ResearchInputs,
                reason: ParseDropReason::CurrencyOrPeriodMismatch,
                dropped: CollectedCount::new(1_u32),
                kept: CollectedCount::new(0_u32),
                detail: DiagnosticText::new("annual-statements-unusable"),
            }]
        );
    }

    #[test]
    fn annual_fundamentals_emits_mismatch_drop_when_share_count_unit_is_not_count() {
        let symbol = Symbol::try_new("005930").expect("심볼");
        for (share_source, expected_source) in [
            (FinancialSource::Dart, DataSource::DartFundamentals),
            (FinancialSource::SecEdgar, DataSource::SecEdgar),
        ] {
            let bad_shares = ScriptedFundamentals {
                statements: BTreeMap::from([
                    (
                        2025_i32,
                        DataAvailability::Available(vec![statement_lines(
                            &symbol,
                            date(2025, 12, 31),
                            Currency::Krw,
                            share_source,
                            &complete_rows(None),
                        )]),
                    ),
                    (
                        2024_i32,
                        DataAvailability::Available(vec![statement_lines(
                            &symbol,
                            date(2024, 12, 31),
                            Currency::Krw,
                            share_source,
                            &complete_rows(None),
                        )]),
                    ),
                ]),
                share_unit: FinancialUnit::Currency(Currency::Krw),
                share_source,
            };
            let share_sink = CaptureSink::default();
            assert_eq!(
                block_on(read_annual_fundamentals_with_diagnostics(
                    &bad_shares,
                    &symbol,
                    now(),
                    Some(&share_sink),
                )),
                FundamentalsReading::NoData
            );
            assert_eq!(
                share_sink.drops(),
                vec![ParseDropDiagnosis {
                    source: ParseDropSource::from_data_source(expected_source),
                    stage: ParseDropStage::ResearchInputs,
                    reason: ParseDropReason::CurrencyOrPeriodMismatch,
                    dropped: CollectedCount::new(1_u32),
                    kept: CollectedCount::new(0_u32),
                    detail: DiagnosticText::new("share-count-unit-not-count"),
                }]
            );
        }
    }
}
