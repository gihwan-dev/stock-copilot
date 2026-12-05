#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use application::{
        AiEvent, BriefingOutcome, BriefingSource, CandidateEvidence, DashboardSubject,
        DiscoverCandidates, DiscoveryError, DiscoveryExtras, DiscoveryLists, HttpStatus,
        IsolationCheck, PortError, PortErrorKind, ReadEndpoint, RetryDelay, RunInput,
        UnavailableCause, candidate_grounds, research_dashboard_subject,
    };
    use domain::{
        CapBand, Currency, DiscoveryQuota, DiscoverySeed, DiscoverySlots, DiscoverySource,
        EvidenceGrounds, EvidenceKind, InformationSource, KnownMarket, Nanosecond, NumericInput,
        OffsetSeconds, SectorComposition, SectorId, SectorStockRow, StockRanking, Symbol,
        Timestamp, UnixSeconds, UntrustedText,
    };
    use testkit_ports::Script;
    use testkit_ports::chat_fakes::{AiProviderCall, ScriptedAiEventStream, ScriptedAiProvider};

    fn run<F: Future>(future: F) -> F::Output {
        let mut pinned = std::pin::pin!(future);
        match pinned
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("즉시 완료"),
        }
    }
    fn at() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_800_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }
    fn symbol(value: &str) -> Symbol {
        Symbol::try_new(value).expect("심볼")
    }
    fn sector(id: &str, rows: &[(&str, &str)]) -> SectorComposition {
        SectorComposition::from_stocks_response(
            SectorId::try_new(id).expect("섹터"),
            KnownMarket::Kr,
            rows.iter()
                .map(|(value, cap)| SectorStockRow {
                    symbol: symbol(value),
                    currency: Currency::Krw,
                    market_capitalization: Some(NumericInput::try_new(cap).expect("숫자")),
                    trading_amount: None,
                })
                .collect(),
            at(),
        )
        .expect("섹터 구성")
    }
    fn unavailable(endpoint: ReadEndpoint) -> PortError {
        PortError::new(
            endpoint,
            HttpStatus::NotReceived,
            PortErrorKind::Unavailable {
                cause: UnavailableCause::Network,
                retry: RetryDelay::Unknown,
            },
        )
    }

    #[derive(Default)]
    struct Lists {
        rankings: Script<(), Result<Vec<StockRanking>, PortError>>,
        sectors: Script<(), Result<Vec<SectorComposition>, PortError>>,
        supply: Script<(), Result<Vec<Symbol>, PortError>>,
    }
    impl DiscoveryLists for Lists {
        async fn rankings(&self) -> Result<Vec<StockRanking>, PortError> {
            self.rankings.run(()).await
        }
        async fn sectors(&self) -> Result<Vec<SectorComposition>, PortError> {
            self.sectors.run(()).await
        }
        async fn supply_leaders(&self) -> Result<Vec<Symbol>, PortError> {
            self.supply.run(()).await
        }
    }

    #[test]
    fn linked_listings_join_as_sources_and_cap_references_only_size_them() {
        let lists = Lists::default();
        lists.rankings.push(Ok(Vec::new()));
        lists.sectors.push(Ok(Vec::new()));
        lists
            .supply
            .push(Ok(vec![symbol("000001"), symbol("000002")]));
        let extras = DiscoveryExtras {
            linked: vec![
                (symbol("000001"), DiscoverySource::Disclosure),
                (symbol("000003"), DiscoverySource::News),
                (symbol("000009"), DiscoverySource::News),
            ],
            cap_references: vec![sector(
                "reference",
                &[
                    ("000001", "20000000000000"),
                    ("000003", "2000000000000"),
                    ("000007", "30000000000000"),
                ],
            )],
            listed: None,
        };
        let report = run(DiscoverCandidates {
            lists: &lists,
            quota: DiscoveryQuota::DEFAULT,
        }
        .execute_with(
            &BTreeSet::from([symbol("000009")]),
            DiscoverySeed::new(5),
            extras,
        ))
        .expect("발굴");
        let mut chosen: Vec<_> = report
            .candidates
            .iter()
            .map(|candidate| {
                (
                    candidate.symbol().clone(),
                    candidate.band(),
                    candidate.sources().to_vec(),
                )
            })
            .collect();
        chosen.sort_by(|left, right| left.0.cmp(&right.0));
        assert_eq!(
            chosen,
            vec![
                (
                    symbol("000001"),
                    CapBand::Large,
                    vec![DiscoverySource::Supply, DiscoverySource::Disclosure]
                ),
                (
                    symbol("000002"),
                    CapBand::Small,
                    vec![DiscoverySource::Supply]
                ),
                (symbol("000003"), CapBand::Mid, vec![DiscoverySource::News]),
            ]
        );
    }

    #[test]
    fn symbols_outside_the_listed_set_are_dropped_before_they_can_take_a_slot() {
        let quota = DiscoveryQuota {
            large: DiscoverySlots::new(0),
            mid: DiscoverySlots::new(0),
            small: DiscoverySlots::new(2),
        };
        let chosen = |listed: Option<BTreeSet<Symbol>>| {
            let lists = Lists::default();
            lists.rankings.push(Ok(Vec::new()));
            lists.sectors.push(Ok(Vec::new()));
            lists.supply.push(Ok(vec![
                symbol("999991"),
                symbol("999992"),
                symbol("000001"),
                symbol("000002"),
            ]));
            let extras = DiscoveryExtras {
                linked: vec![
                    (symbol("999991"), DiscoverySource::News),
                    (symbol("999992"), DiscoverySource::News),
                ],
                cap_references: Vec::new(),
                listed,
            };
            let mut symbols = run(DiscoverCandidates {
                lists: &lists,
                quota,
            }
            .execute_with(&BTreeSet::new(), DiscoverySeed::new(1), extras))
            .expect("목록")
            .candidates
            .iter()
            .map(|candidate| candidate.symbol().clone())
            .collect::<Vec<_>>();
            symbols.sort();
            symbols
        };
        assert_eq!(chosen(None), vec![symbol("999991"), symbol("999992")]);
        assert_eq!(
            chosen(Some([symbol("000001"), symbol("000002")].into())),
            vec![symbol("000001"), symbol("000002")]
        );
        assert_eq!(chosen(Some(BTreeSet::new())), Vec::new());
    }

    #[test]
    fn linked_listings_cannot_stand_in_for_broker_lists_that_all_failed() {
        let lists = Lists::default();
        lists
            .rankings
            .push(Err(unavailable(ReadEndpoint::Rankings)));
        lists
            .sectors
            .push(Err(unavailable(ReadEndpoint::SectorComposition)));
        lists
            .supply
            .push(Err(unavailable(ReadEndpoint::InvestorTradingRankings)));
        let extras = DiscoveryExtras {
            linked: vec![(symbol("000001"), DiscoverySource::News)],
            cap_references: Vec::new(),
            listed: None,
        };
        let outcome = run(DiscoverCandidates {
            lists: &lists,
            quota: DiscoveryQuota::DEFAULT,
        }
        .execute_with(&BTreeSet::new(), DiscoverySeed::new(1), extras));
        let Err(DiscoveryError::NoList(failed)) = outcome else {
            panic!("목록이 모두 실패")
        };
        assert_eq!(failed.len(), 3);
    }

    fn evidence(kind: EvidenceKind, title: &str) -> CandidateEvidence {
        CandidateEvidence {
            kind,
            source: BriefingSource {
                title: UntrustedText::try_new(title).expect("제목"),
                observed_at: at(),
                origin: InformationSource::Web,
                url: None,
            },
        }
    }

    #[test]
    fn evidence_kinds_decide_the_grounds_and_label_the_title_without_touching_the_rest() {
        let quote = evidence(EvidenceKind::Quote, "합성 일봉");
        let supply = evidence(EvidenceKind::Supply, "합성 수급");
        let filing = evidence(EvidenceKind::Disclosure, "합성 공시");
        assert_eq!(candidate_grounds(&[]), EvidenceGrounds::Absent);
        assert_eq!(
            candidate_grounds(&[quote.clone(), supply.clone()]),
            EvidenceGrounds::MarketOnly
        );
        assert_eq!(
            candidate_grounds(&[quote.clone(), filing.clone()]),
            EvidenceGrounds::Substantive
        );
        for (item, label) in [
            (&quote, "시세 · 합성 일봉"),
            (&supply, "수급 · 합성 수급"),
            (&filing, "공시 · 합성 공시"),
            (
                &evidence(EvidenceKind::Financials, "합성 재무"),
                "재무 · 합성 재무",
            ),
            (
                &evidence(EvidenceKind::News, "합성 기사"),
                "기사 · 합성 기사",
            ),
            (&evidence(EvidenceKind::Web, "합성 웹"), "합성 웹"),
        ] {
            let labeled = item.labeled();
            assert_eq!(labeled.title.as_untrusted_str(), label);
            assert_eq!(labeled.observed_at, item.source.observed_at);
            assert_eq!(labeled.origin, item.source.origin);
            assert_eq!(labeled.url, item.source.url);
        }
    }

    #[test]
    fn the_candidate_prompt_forbids_market_attention_as_a_reason_and_shows_the_kinds() {
        let ai = ScriptedAiProvider::default();
        ai.script_run()
            .push(Ok(ScriptedAiEventStream::from_events(vec![
            AiEvent::IsolationChecked(IsolationCheck::Passed),
            AiEvent::TextDelta(
                UntrustedText::try_new(
                    "이유 설비 투자를 공시했다 [2]\n위험 변동이 있다 [1]\n확인 조건 가동 시점 [2]",
                )
                .expect("본문"),
            ),
        ])));
        let sources = [
            evidence(EvidenceKind::Quote, "합성 일봉").labeled(),
            evidence(EvidenceKind::Disclosure, "합성 공시").labeled(),
        ];
        let subject = DashboardSubject::Candidate(
            symbol("TEST"),
            domain::DisplayInstrumentName::try_new("합성 기업").expect("이름"),
        );
        let outcome = run(research_dashboard_subject(&ai, &subject, &sources, at()));
        let BriefingOutcome::Completed { sources: cited, .. } = outcome else {
            panic!("근거가 있는 세 항목")
        };
        assert_eq!(cited, sources);
        let calls = ai.calls();
        let Some(AiProviderCall::Run(spec)) = calls.first() else {
            panic!("분석 실행")
        };
        let RunInput::Analysis(prompt) = spec.input() else {
            panic!("분석 전용")
        };
        let text = prompt.as_str();
        assert!(text.contains("거래대금·순위·관심 같은 시장 주목도는 이유로 쓰지 않는다"));
        assert!(text.contains("이유는 공시·재무·기사 근거에만 기대어 쓰고"));
        assert!(text.contains("시세 · 합성 일봉") && text.contains("공시 · 합성 공시"));
    }
}
