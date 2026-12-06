use crate::{
    CollectedEntry, PublicationTime, RecordWakeTriggers, SystemPortError, WakeTriggerOutcome,
    WakeTriggerRepository,
};
use domain::{
    HoldingStatus, InstrumentId, Nanosecond, NormalizedUrl, SpanSeconds, TimeSpan, Timestamp,
    WakeThresholds, disclosure_revision,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedArrival {
    pub entry: CollectedEntry,
    pub published_at: PublicationTime,
    pub collected_at: Timestamp,
    pub instruments: Vec<InstrumentId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentNews {
    pub instrument: InstrumentId,
    pub published: Vec<Timestamp>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewsBurstWindow {
    seen: BTreeMap<InstrumentId, BTreeMap<NormalizedUrl, Timestamp>>,
}

fn window_start(now: Timestamp) -> Timestamp {
    match TimeSpan::try_new(SpanSeconds::new(3_600), Nanosecond::new(0))
        .and_then(|hour| now.checked_sub(hour))
    {
        Ok(start) => start,
        Err(_error) => now,
    }
}

fn holding_status(held: &BTreeSet<InstrumentId>, instrument: &InstrumentId) -> HoldingStatus {
    if held.contains(instrument) {
        HoldingStatus::Held
    } else {
        HoldingStatus::NotHeld
    }
}

impl NewsBurstWindow {
    pub fn observe(&mut self, arrivals: &[LinkedArrival], now: Timestamp) -> Vec<RecentNews> {
        let mut touched = BTreeSet::new();
        for arrival in arrivals {
            let CollectedEntry::News(item) = &arrival.entry else {
                continue;
            };
            let at = match arrival.published_at {
                PublicationTime::Known(published) => published,
                PublicationTime::NotProvided => arrival.collected_at,
            };
            for instrument in &arrival.instruments {
                let _previous = self
                    .seen
                    .entry(instrument.clone())
                    .or_default()
                    .insert(item.collected().url().clone(), at);
                let _fresh = touched.insert(instrument.clone());
            }
        }
        let start = window_start(now);
        for times in self.seen.values_mut() {
            times.retain(|_url, at| start < *at);
        }
        self.seen.retain(|_instrument, times| !times.is_empty());
        touched
            .into_iter()
            .map(|instrument| RecentNews {
                published: match self.seen.get(&instrument) {
                    Some(times) => times.values().copied().collect(),
                    None => Vec::new(),
                },
                instrument,
            })
            .collect()
    }
}

#[derive(Debug)]
pub struct RecordArrivalTriggers<'a, Repository> {
    pub triggers: RecordWakeTriggers<'a, Repository>,
    pub thresholds: WakeThresholds,
}

impl<Repository: WakeTriggerRepository> RecordArrivalTriggers<'_, Repository> {
    pub async fn disclosures(
        &self,
        arrivals: &[LinkedArrival],
        held: &BTreeSet<InstrumentId>,
    ) -> Result<Vec<WakeTriggerOutcome>, SystemPortError> {
        let mut outcomes = Vec::new();
        for arrival in arrivals {
            let CollectedEntry::Disclosure(disclosure) = &arrival.entry else {
                continue;
            };
            let revision = disclosure_revision(disclosure.collected().title());
            for instrument in &arrival.instruments {
                let holding = holding_status(held, instrument);
                outcomes.push(
                    self.triggers
                        .disclosure(disclosure, instrument, revision, holding)
                        .await?,
                );
            }
        }
        Ok(outcomes)
    }

    pub async fn news(
        &self,
        recent: &[RecentNews],
        now: Timestamp,
    ) -> Result<Vec<WakeTriggerOutcome>, SystemPortError> {
        let mut outcomes = Vec::new();
        for news in recent {
            outcomes.push(
                self.triggers
                    .news_burst_with(&news.instrument, &news.published, now, self.thresholds)
                    .await?,
            );
        }
        Ok(outcomes)
    }
}
