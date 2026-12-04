#[cfg(test)]
mod tests {
    use domain::{
        AiProbability, AiProbabilityInput, CalibrationEstimateId, CalibrationFact,
        CalibrationInstant, CalibrationInterval, CalibrationKey, CalibrationModel,
        CalibrationOutcome, CollectedItem, DisclosureSource, Horizon, HorizonSelection,
        InformationSource, InstrumentId, ModelIdentityPart, Nanosecond, NewsSource, NormalizedUrl,
        SavedCalibrationFact, TimeError, TimeIntervalError, UnixSeconds, UntrustedText,
    };

    fn instant(seconds: i64) -> CalibrationInstant {
        CalibrationInstant::from_parts(UnixSeconds::new(seconds), Nanosecond::new(0)).expect("시각")
    }
    fn key() -> CalibrationKey {
        CalibrationKey::new(
            CalibrationModel::new(
                ModelIdentityPart::try_new("claude").expect("제공자"),
                ModelIdentityPart::try_new("model").expect("모델"),
                ModelIdentityPart::try_new("v1").expect("버전"),
            ),
            Horizon::new(HorizonSelection::FewDays),
        )
    }

    #[test]
    fn calibration_instant_and_interval_restore_from_saved_parts() {
        let start = instant(1_000);
        assert_eq!(start.utc_seconds(), UnixSeconds::new(1_000));
        assert_eq!(start.nanosecond(), Nanosecond::new(0));
        let precise = CalibrationInstant::from_parts(UnixSeconds::new(1_000), Nanosecond::new(5))
            .expect("나노초");
        assert_eq!(precise.nanosecond(), Nanosecond::new(5));
        assert!(precise > start);
        assert_eq!(
            CalibrationInstant::from_parts(UnixSeconds::new(1_000), Nanosecond::new(1_000_000_000)),
            Err(TimeError::InvalidComponent)
        );
        let interval = CalibrationInterval::try_new(start, precise).expect("구간");
        assert_eq!(interval.start(), start);
        assert_eq!(interval.end(), precise);
        assert_eq!(
            CalibrationInterval::try_new(start, start),
            Err(TimeIntervalError::NonIncreasing)
        );
        assert_eq!(
            CalibrationInterval::try_new(precise, start),
            Err(TimeIntervalError::NonIncreasing)
        );
    }

    #[test]
    fn calibration_fact_restores_every_saved_field() {
        let interval = CalibrationInterval::try_new(instant(1_000), instant(2_000)).expect("구간");
        let probability =
            AiProbability::parse(&AiProbabilityInput::try_new("70").expect("입력")).expect("확률");
        for outcome in [CalibrationOutcome::Hit, CalibrationOutcome::Miss] {
            let fact = CalibrationFact::restore_from_saved_state(SavedCalibrationFact {
                id: CalibrationEstimateId::try_new("estimate").expect("식별자"),
                instrument: InstrumentId::try_new("sample").expect("종목"),
                key: key(),
                interval,
                predicted_probability: probability,
                outcome,
            });
            assert_eq!(fact.outcome(), outcome);
            let estimate = fact.estimate();
            assert_eq!(estimate.id().as_str(), "estimate");
            assert_eq!(
                estimate.instrument(),
                &InstrumentId::try_new("sample").expect("종목")
            );
            assert_eq!(estimate.key(), &key());
            assert_eq!(estimate.interval(), interval);
            assert_eq!(estimate.predicted_probability(), probability);
        }
    }

    #[test]
    fn collected_item_restores_saved_source_and_empty_text() {
        let url = NormalizedUrl::try_new("https://example.com/a").expect("주소");
        let empty = UntrustedText::empty();
        assert_eq!(empty.as_untrusted_str(), "");
        assert_eq!(empty, UntrustedText::try_new("").expect("빈 문자열"));
        for source in [
            InformationSource::Web,
            InformationSource::News(NewsSource::Yonhap),
            InformationSource::Disclosure(DisclosureSource::Dart),
        ] {
            let item = CollectedItem::from_saved_source(
                source.clone(),
                url.clone(),
                empty.clone(),
                Some(UntrustedText::try_new("본문").expect("본문")),
            );
            assert_eq!(item.source(), &source);
            assert_eq!(item.url(), &url);
            assert_eq!(item.title(), &empty);
            assert_eq!(
                item.body().map(UntrustedText::as_untrusted_str),
                Some("본문")
            );
        }
        let untitled = CollectedItem::from_saved_source(InformationSource::Web, url, empty, None);
        assert_eq!(untitled.body(), None);
    }
}
