#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::future::Future;
    use std::sync::{Arc, RwLock};
    use std::task::{Context, Poll, Waker};

    use application::{
        CollectedEntry, DailyMove, EventBusBuilder, EventSubscriber, LinkedArrival,
        NewsBurstWindow, PublicationTime, RecentNews, RecordArrivalTriggers, RecordWakeTriggers,
        SubscriberFailure, SystemPortError, TriggerWrite, WakeTriggerOutcome,
        WakeTriggerRepository,
    };
    use domain::{
        Currency, Disclosure, DisclosureAction, DisclosureGrade, DomainEvent, DomainEventKind,
        HoldingStatus, InstrumentId, KindReceiptNo, MovePercent, Nanosecond, NewsBurstCount,
        NewsItem, NewsSource, NormalizedUrl, NumericInput, OffsetSeconds, Price, ReceiptNo,
        Timestamp, TriggerJudgement, UnixSeconds, UntrustedText, WakeThresholds, WakeTrigger,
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

    #[derive(Debug, Default)]
    struct Journal {
        writes: RwLock<Vec<WakeTrigger>>,
    }

    impl WakeTriggerRepository for Journal {
        fn record(
            &self,
            trigger: &WakeTrigger,
        ) -> impl Future<Output = Result<TriggerWrite, SystemPortError>> + Send {
            let mut writes = self.writes.write().expect("잠금");
            let written = if writes.contains(trigger) {
                TriggerWrite::AlreadyRecorded
            } else {
                writes.push(trigger.clone());
                TriggerWrite::Recorded
            };
            std::future::ready(Ok(written))
        }
    }

    struct Recorder(Arc<RwLock<Vec<DomainEvent>>>);

    impl EventSubscriber for Recorder {
        fn on_event(&self, event: &DomainEvent) -> Result<(), SubscriberFailure> {
            self.0
                .write()
                .map_err(|_poison| SubscriberFailure::Unavailable)?
                .push(event.clone());
            Ok(())
        }
    }

    fn bus(events: &Arc<RwLock<Vec<DomainEvent>>>) -> application::EventBus {
        let mut builder = EventBusBuilder::default();
        let _id = builder.subscribe(
            [
                DomainEventKind::DisclosureTriggerRecorded,
                DomainEventKind::PriceMoved,
                DomainEventKind::NewsActivityIncreased,
            ]
            .into(),
            Recorder(Arc::clone(events)),
        );
        builder.build()
    }

    fn id(raw: &str) -> InstrumentId {
        InstrumentId::try_new(raw).expect("종목")
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn price(text: &str) -> Price {
        Price::parse(&NumericInput::try_new(text).expect("입력"), Currency::Krw).expect("가격")
    }

    fn thresholds(percent: u8, per_hour: u8) -> WakeThresholds {
        WakeThresholds {
            daily_move: MovePercent::try_new(percent).expect("변동"),
            news_per_hour: NewsBurstCount::try_new(per_hour).expect("건수"),
        }
    }

    fn disclosure(receipt: &str, title: &str) -> LinkedArrival {
        LinkedArrival {
            entry: CollectedEntry::Disclosure(Disclosure::new(
                ReceiptNo::Kind(KindReceiptNo::try_new(receipt).expect("접수")),
                NormalizedUrl::try_new(&format!("https://kind.krx.co.kr/d/{receipt}"))
                    .expect("주소"),
                UntrustedText::try_new(title).expect("제목"),
                None,
            )),
            published_at: PublicationTime::NotProvided,
            collected_at: at(10_000),
            instruments: vec![id("held"), id("watched")],
        }
    }

    fn news(path: &str, published: PublicationTime, collected: i64) -> LinkedArrival {
        LinkedArrival {
            entry: CollectedEntry::News(NewsItem::new(
                NewsSource::Yonhap,
                NormalizedUrl::try_new(&format!("https://www.yna.co.kr/{path}")).expect("주소"),
                UntrustedText::try_new("기사").expect("제목"),
                None,
            )),
            published_at: published,
            collected_at: at(collected),
            instruments: vec![id("held")],
        }
    }

    #[test]
    fn arrived_disclosures_wake_only_for_held_instruments_and_corrections_step_down() {
        let journal = Journal::default();
        let events = Arc::new(RwLock::new(Vec::new()));
        let bus = bus(&events);
        let record = RecordArrivalTriggers {
            triggers: RecordWakeTriggers {
                repository: &journal,
                events: &bus,
            },
            thresholds: WakeThresholds::default(),
        };
        let held = BTreeSet::from([id("held")]);
        let arrivals = [
            disclosure("20261207000001", "매매거래정지"),
            disclosure("20261207000002", "[기재정정]매매거래정지"),
            news("skip", PublicationTime::NotProvided, 10_000),
        ];
        let outcomes = block_on(record.disclosures(&arrivals, &held)).expect("기록");
        assert_eq!(outcomes.len(), 4);
        let recorded: Vec<(DisclosureGrade, DisclosureAction, InstrumentId)> = journal
            .writes
            .read()
            .expect("잠금")
            .iter()
            .filter_map(|trigger| match trigger {
                WakeTrigger::Disclosure {
                    grade,
                    action,
                    instrument,
                    ..
                } => Some((*grade, *action, instrument.clone())),
                WakeTrigger::PriceMove(_) | WakeTrigger::NewsBurst(_) => None,
            })
            .collect();
        assert_eq!(
            recorded,
            vec![
                (
                    DisclosureGrade::Urgent,
                    DisclosureAction::WakeAndNotify,
                    id("held")
                ),
                (DisclosureGrade::High, DisclosureAction::Wake, id("held")),
            ]
        );
        assert_eq!(
            outcomes
                .iter()
                .filter(|outcome| {
                    **outcome
                        == WakeTriggerOutcome::DisclosureNotWaking(DisclosureAction::CollectOnly)
                })
                .count(),
            2
        );
        assert_eq!(events.read().expect("잠금").len(), 2);
    }

    #[test]
    fn news_window_counts_each_article_once_within_the_last_hour() {
        let mut window = NewsBurstWindow::default();
        let now = at(10_000);
        let first = window.observe(
            &[
                news("a", PublicationTime::Known(at(9_000)), 9_100),
                news("a", PublicationTime::Known(at(9_000)), 9_200),
                news("old", PublicationTime::Known(at(6_000)), 9_300),
                news("b", PublicationTime::NotProvided, 9_500),
                disclosure("20261207000003", "매매거래정지"),
            ],
            now,
        );
        assert_eq!(
            first,
            vec![RecentNews {
                instrument: id("held"),
                published: vec![at(9_000), at(9_500)],
            }]
        );
        let later = window.observe(
            &[news("c", PublicationTime::Known(at(12_700)), 12_700)],
            at(12_700),
        );
        assert_eq!(
            later,
            vec![RecentNews {
                instrument: id("held"),
                published: vec![at(9_500), at(12_700)],
            }]
        );
        assert_eq!(window.observe(&[], at(20_000)), Vec::new());
    }

    #[test]
    fn news_bursts_follow_the_saved_hourly_count() {
        let journal = Journal::default();
        let events = Arc::new(RwLock::new(Vec::new()));
        let bus = bus(&events);
        let recent = [RecentNews {
            instrument: id("held"),
            published: vec![at(9_000), at(9_500)],
        }];
        let lenient = RecordArrivalTriggers {
            triggers: RecordWakeTriggers {
                repository: &journal,
                events: &bus,
            },
            thresholds: WakeThresholds::default(),
        };
        assert_eq!(
            block_on(lenient.news(&recent, at(10_000))),
            Ok(vec![WakeTriggerOutcome::NotTriggered(
                TriggerJudgement::Quiet
            )])
        );
        let strict = RecordArrivalTriggers {
            triggers: RecordWakeTriggers {
                repository: &journal,
                events: &bus,
            },
            thresholds: thresholds(5, 2),
        };
        let outcomes = block_on(strict.news(&recent, at(10_000))).expect("기록");
        let [WakeTriggerOutcome::Recorded(trigger, _report)] = outcomes.as_slice() else {
            panic!("뉴스 급증 기록");
        };
        assert_eq!(*trigger, WakeTrigger::NewsBurst(id("held")));
        assert_eq!(
            events.read().expect("잠금").as_slice(),
            &[DomainEvent::NewsActivityIncreased(id("held"))]
        );
    }

    #[test]
    fn price_moves_follow_the_saved_daily_percent() {
        let journal = Journal::default();
        let events = Arc::new(RwLock::new(Vec::new()));
        let bus = bus(&events);
        let triggers = RecordWakeTriggers {
            repository: &journal,
            events: &bus,
        };
        let moved = DailyMove {
            previous_close: price("10000"),
            current: price("10300"),
        };
        assert_eq!(
            block_on(triggers.price_move_with(
                &id("held"),
                HoldingStatus::Held,
                moved,
                WakeThresholds::default()
            )),
            Ok(WakeTriggerOutcome::NotTriggered(TriggerJudgement::Quiet))
        );
        assert_eq!(
            block_on(triggers.price_move_with(
                &id("held"),
                HoldingStatus::NotHeld,
                moved,
                thresholds(3, 5)
            )),
            Ok(WakeTriggerOutcome::NotTriggered(TriggerJudgement::Quiet))
        );
        let outcome = block_on(triggers.price_move_with(
            &id("held"),
            HoldingStatus::Held,
            moved,
            thresholds(3, 5),
        ))
        .expect("기록");
        let WakeTriggerOutcome::Recorded(trigger, _report) = outcome else {
            panic!("가격 급변 기록");
        };
        assert_eq!(trigger, WakeTrigger::PriceMove(id("held")));
        let falling = DailyMove {
            previous_close: price("10000"),
            current: price("9690"),
        };
        let Ok(WakeTriggerOutcome::Recorded(fallen, _fallen_report)) = block_on(
            triggers.price_move_with(&id("other"), HoldingStatus::Held, falling, thresholds(3, 5)),
        ) else {
            panic!("하락 기록");
        };
        assert_eq!(fallen, WakeTrigger::PriceMove(id("other")));
        assert_eq!(
            events.read().expect("잠금").as_slice(),
            &[
                DomainEvent::PriceMoved(id("held")),
                DomainEvent::PriceMoved(id("other"))
            ]
        );
    }
}
