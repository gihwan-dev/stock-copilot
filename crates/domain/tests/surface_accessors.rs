#[cfg(test)]
mod tests {
    use domain::{
        AccountId, AcquisitionPrice, AiBodyReadToggle, BrokerAccountNumberInput, BrokerAccountRow,
        BrokerAccountTypeCode, BuyingPower, CalendarDate, CalendarYear, CashAccessDenial,
        CashObservation, CashObservationFailure, ChangeReason, Claim, ClaimContent, ClaimId,
        ClaimRole, ConcentrationFloor, ConcentrationThreshold, Currency, DataSource, DayNumber,
        DisplayInstrumentName, Evidence, EvidenceItemId, EvidenceRef, EvidenceUrl, Holding,
        HoldingObservation, InstrumentId, KnownMarket, Market, MarketCalendar, MarketDataError,
        MarketSession, Money, MonthNumber, Nanosecond, NewsClusterBook, NewsItem, NewsSource,
        NormalizedUrl, NumericInput, OffsetSeconds, PortfolioError, ProposalLifetime,
        ProposalLifetimeError, ProposedChange, Quantity, ResearchClaim, ResearchClaimText,
        ResearchCount, ResolvedOrderInstrument, SessionData, SessionInformation,
        SourceAiBodyReadSettings, SpanSeconds, Symbol, Thesis, ThesisOperation, ThesisPatch,
        TimeInterval, TimedNews, Timestamp, UnixSeconds, UntrustedText, prepare_news_for_ai,
    };

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    fn text(raw: &str) -> UntrustedText {
        UntrustedText::try_new(raw).expect("문구")
    }

    fn url(raw: &str) -> NormalizedUrl {
        NormalizedUrl::try_new(raw).expect("주소")
    }

    fn money(raw: &str, currency: Currency) -> Money {
        Money::parse(&NumericInput::try_new(raw).expect("입력"), currency).expect("금액")
    }

    fn timed(raw_url: &str, title: &str, seconds: i64) -> TimedNews {
        TimedNews::new(
            NewsItem::new(NewsSource::Hankyung, url(raw_url), text(title), None),
            at(seconds),
        )
    }

    #[test]
    fn news_clusters_expose_instrument_representative_time_and_all_clusters() {
        let samsung = InstrumentId::try_new("KR7005930003").expect("종목");
        let hynix = InstrumentId::try_new("KR7000660001").expect("종목");
        let mut book = NewsClusterBook::new();
        assert!(book.clusters().is_empty(), "새 묶음 책은 비어 있다");
        let _first = book.admit(
            &samsung,
            timed(
                "https://a.example.com/1",
                "삼성전자 영업이익 10조",
                1_800_000_000,
            ),
        );
        let _second = book.admit(
            &hynix,
            timed(
                "https://b.example.com/2",
                "하이닉스 감산 발표",
                1_800_000_060,
            ),
        );
        let clusters = book.clusters();
        assert_eq!(clusters.len(), 2, "종목마다 묶음 하나");
        assert_eq!(clusters[0].instrument(), &samsung, "첫 묶음 종목");
        assert_eq!(clusters[1].instrument(), &hynix, "둘째 묶음 종목");
        assert_eq!(
            clusters[0].representative().published_at(),
            at(1_800_000_000),
            "대표 기사 발행 시각"
        );
        assert_eq!(
            clusters[1].representative().published_at(),
            at(1_800_000_060),
            "둘째 대표 기사 발행 시각"
        );
        assert_eq!(
            clusters[1].representative().item().collected().title(),
            &text("하이닉스 감산 발표"),
            "대표 기사 제목"
        );
    }

    #[test]
    fn body_read_settings_store_each_switchable_source_independently() {
        let switchable = [
            NewsSource::Hankyung,
            NewsSource::Maekyung,
            NewsSource::Edaily,
            NewsSource::BankOfKorea,
            NewsSource::FederalReserve,
            NewsSource::YahooFinance,
        ];
        for (index, enabled) in switchable.iter().enumerate() {
            let mut settings = SourceAiBodyReadSettings::all_disabled();
            settings
                .set(enabled, AiBodyReadToggle::Enabled)
                .expect("켤 수 있는 출처");
            let toggles: Vec<AiBodyReadToggle> = switchable
                .iter()
                .map(|other| settings.toggle_for(other))
                .collect();
            let mut expected = vec![AiBodyReadToggle::Disabled; switchable.len()];
            expected
                .iter_mut()
                .skip(index)
                .take(1)
                .for_each(|slot| *slot = AiBodyReadToggle::Enabled);
            assert_eq!(toggles, expected, "{enabled:?}만 켜진다");
            settings
                .set(enabled, AiBodyReadToggle::Disabled)
                .expect("다시 끄기");
            assert_eq!(
                settings,
                SourceAiBodyReadSettings::all_disabled(),
                "끄면 처음과 같다"
            );
        }
    }

    #[test]
    fn prepared_ai_news_keeps_its_source() {
        let item = NewsItem::new(
            NewsSource::Maekyung,
            url("https://www.mk.co.kr/news/1"),
            text("제목"),
            Some(text("요약")),
        );
        let prepared = prepare_news_for_ai(&item, None, &SourceAiBodyReadSettings::default());
        assert_eq!(prepared.source(), &NewsSource::Maekyung, "출처 보존");
        assert_eq!(prepared.title(), &text("제목"), "제목 보존");
        assert_eq!(
            prepared.url(),
            &url("https://www.mk.co.kr/news/1"),
            "주소 보존"
        );
        assert_eq!(prepared.body(), None, "본문 끔");
    }

    #[test]
    fn broker_reported_instrument_checks_the_symbol_against_its_market() {
        let kr = ResolvedOrderInstrument::reported_by_broker(
            Symbol::try_new("005930").expect("심볼"),
            KnownMarket::Kr,
        )
        .expect("국내 종목");
        assert_eq!(kr.symbol().as_str(), "005930", "심볼 보존");
        assert_eq!(kr.market(), Market::Kr, "국내 시장");
        let us = ResolvedOrderInstrument::reported_by_broker(
            Symbol::try_new("AAPL").expect("심볼"),
            KnownMarket::Us,
        )
        .expect("미국 종목");
        assert_eq!(us.market(), Market::Us, "미국 시장");
        for (raw, market) in [
            ("05930", KnownMarket::Kr),
            ("0059301", KnownMarket::Kr),
            ("1AAPL", KnownMarket::Us),
            ("aapl", KnownMarket::Us),
        ] {
            assert_eq!(
                ResolvedOrderInstrument::reported_by_broker(
                    Symbol::try_new(raw).expect("심볼"),
                    market,
                ),
                Err(MarketDataError::InvalidSymbol),
                "{raw}는 {market:?} 심볼이 아니다"
            );
        }
    }

    #[test]
    fn research_claim_text_and_claim_are_readable() {
        let claim_text = ResearchClaimText::try_new("매출이 늘었다").expect("문구");
        assert_eq!(claim_text.as_str(), "매출이 늘었다", "문구 보존");
        let claim = ResearchClaim::try_new(
            claim_text.clone(),
            vec![EvidenceItemId::try_new("q1").expect("근거")],
        )
        .expect("주장");
        assert_eq!(claim.text(), &claim_text, "주장 문구");
        assert_eq!(claim.text().as_str(), "매출이 늘었다", "주장 문구 문자열");
    }

    fn date(day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(4),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn kr_trading_day(day: u8) -> MarketSession {
        let open = i64::from(day)
            .checked_sub(1)
            .and_then(|offset| offset.checked_mul(86_400))
            .and_then(|offset| offset.checked_add(1_775_001_600))
            .expect("개장");
        MarketSession::try_new(
            date(day),
            SessionInformation::Kr {
                pre_market: None,
                regular_market: Some(
                    SessionData::try_new(
                        TimeInterval::try_new(
                            at(open),
                            at(open.checked_add(23_400).expect("마감")),
                        )
                        .expect("구간"),
                        None,
                    )
                    .expect("세션"),
                ),
                after_market: None,
            },
        )
        .expect("거래일")
    }

    #[test]
    fn korean_gaps_around_a_trading_day_become_korean_holidays() {
        let calendar =
            MarketCalendar::try_new(kr_trading_day(1), kr_trading_day(3), kr_trading_day(6))
                .expect("달력");
        let implied = calendar.implied_holidays();
        let days: Vec<CalendarDate> = implied
            .iter()
            .map(|holiday| holiday.today().date())
            .collect();
        assert_eq!(
            days,
            vec![date(2), date(4), date(5)],
            "빈 날짜가 휴장일이다"
        );
        for holiday in &implied {
            assert_eq!(holiday.today().market(), Market::Kr, "국내 휴장일");
            assert!(
                holiday.today().sessions().is_empty(),
                "휴장일에는 세션이 없다"
            );
        }
        assert_eq!(
            implied[0].previous_business_day().date(),
            date(1),
            "4/2 앞은 4/1"
        );
        assert_eq!(
            implied[0].next_business_day().date(),
            date(3),
            "4/2 뒤는 4/3"
        );
        assert_eq!(
            implied[1].previous_business_day().date(),
            date(3),
            "4/4 앞은 4/3"
        );
        assert_eq!(
            implied[1].next_business_day().date(),
            date(6),
            "4/4 뒤는 4/6"
        );
    }

    #[test]
    fn proposal_lifetime_reports_its_seconds_within_one_to_six_hundred() {
        for seconds in [1_u64, 60, 600] {
            assert_eq!(
                *ProposalLifetime::try_new(SpanSeconds::new(seconds))
                    .expect("범위 안")
                    .as_seconds()
                    .as_u64(),
                seconds,
                "{seconds}초"
            );
        }
        for seconds in [0_u64, 601] {
            assert_eq!(
                ProposalLifetime::try_new(SpanSeconds::new(seconds)),
                Err(ProposalLifetimeError::OutOfRange),
                "{seconds}초는 범위 밖"
            );
        }
        assert_eq!(
            *ProposalLifetime::default().as_seconds().as_u64(),
            600,
            "기본 600초"
        );
    }

    #[test]
    fn buying_power_from_observation_keeps_observed_value_or_failure() {
        let observed_at = at(1_800_000_000);
        let observed = BuyingPower::new(money("1000000", Currency::Krw), observed_at);
        assert_eq!(
            BuyingPower::from_observation(CashObservation::Observed(observed)),
            observed,
            "관측값 그대로"
        );
        let reason = CashObservationFailure::AccessDenied(CashAccessDenial::Forbidden);
        let failed = BuyingPower::from_observation(CashObservation::Failed {
            currency: Currency::Usd,
            reason,
            observed_at,
        });
        assert_eq!(
            failed.money(),
            Err(PortfolioError::CashLookupFailed(reason)),
            "조회 실패 사유 보존"
        );
        assert_eq!(failed.currency(), Currency::Usd, "통화 보존");
        assert_eq!(failed.observed_at(), observed_at, "관측 시각 보존");
    }

    #[test]
    fn concentration_floors_map_to_their_thresholds() {
        for (floor, expected) in [
            (ConcentrationFloor::Three, 3_u16),
            (ConcentrationFloor::Four, 4),
            (ConcentrationFloor::Five, 5),
            (ConcentrationFloor::Six, 6),
            (ConcentrationFloor::Eight, 8),
            (ConcentrationFloor::Ten, 10),
        ] {
            assert_eq!(
                floor.threshold(),
                ConcentrationThreshold::try_new(expected).expect("기준"),
                "{floor:?}"
            );
        }
    }

    #[test]
    fn broker_account_row_masks_all_but_the_last_four_digits() {
        let row = BrokerAccountRow::from_broker_account_result(
            AccountId::new(7),
            BrokerAccountTypeCode::new("BROKERAGE"),
            BrokerAccountNumberInput::new("123456789012".to_owned()),
            at(1_800_000_000),
        )
        .expect("계좌");
        assert_eq!(row.masked_number().to_string(), "9012", "뒤 4자리만 남긴다");
    }

    #[test]
    fn every_news_source_maps_to_its_data_source() {
        for (news, expected) in [
            (NewsSource::Hankyung, DataSource::Hankyung),
            (NewsSource::Maekyung, DataSource::Maekyung),
            (NewsSource::Yonhap, DataSource::Yonhap),
            (NewsSource::Edaily, DataSource::Edaily),
            (NewsSource::BankOfKorea, DataSource::BankOfKorea),
            (NewsSource::FederalReserve, DataSource::FederalReserve),
            (NewsSource::GoogleNews, DataSource::GoogleNews),
            (NewsSource::YahooFinance, DataSource::YahooFinance),
            (NewsSource::SegyeFinance, DataSource::SegyeFinance),
        ] {
            assert_eq!(DataSource::from_news(&news), expected, "{news:?}");
        }
    }

    fn web_claim(id: &str) -> ProposedChange {
        let content = ClaimContent::try_new(
            text("매출 성장"),
            text("매출 성장률"),
            text("10% 이상"),
            text("공시"),
            text("10% 미만이면 반증"),
        )
        .expect("내용");
        let evidence = Evidence::try_new(vec![EvidenceRef::Web(
            EvidenceUrl::try_new(url("https://example.com/a")).expect("근거 주소"),
        )])
        .expect("근거");
        ProposedChange::new(
            ThesisOperation::AddClaim(Claim::new(
                ClaimId::try_new(id).expect("ID"),
                ClaimRole::Core,
                content,
            )),
            evidence,
            ChangeReason::try_new(text("모델 근거"), text("model"), text("v1")).expect("사유"),
        )
    }

    #[test]
    fn pending_research_count_counts_changes_waiting_for_review() {
        let mut thesis = Thesis::new();
        assert_eq!(*ResearchCount::of_pending(&thesis).as_u16(), 0, "빈 논제");
        thesis
            .apply_batch(
                thesis.version(),
                ThesisPatch::try_new(vec![web_claim("a"), web_claim("b")]).expect("차분"),
            )
            .expect("적용");
        assert_eq!(
            *ResearchCount::of_pending(&thesis).as_u16(),
            2,
            "웹 근거 변경 두 건은 검토 대기"
        );
    }

    #[test]
    fn holding_reported_name_is_absent_until_attached() {
        let holding = Holding::new(
            ResolvedOrderInstrument::reported_by_broker(
                Symbol::try_new("005930").expect("심볼"),
                KnownMarket::Kr,
            )
            .expect("종목"),
            Quantity::parse(&NumericInput::try_new("3").expect("입력")).expect("수량"),
            AcquisitionPrice::try_new(money("70000", Currency::Krw)).expect("원가"),
            HoldingObservation::new(None, None, at(1_800_000_000)),
        )
        .expect("보유");
        assert_eq!(holding.reported_name(), None, "보고 이름 없음");
        let name = DisplayInstrumentName::try_new("삼성전자").expect("이름");
        let named = holding.with_reported_name(name.clone());
        assert_eq!(named.reported_name(), Some(&name), "보고 이름 보존");
        assert_eq!(
            named.reported_name().map(DisplayInstrumentName::as_str),
            Some("삼성전자"),
            "이름 문자열"
        );
    }
}
