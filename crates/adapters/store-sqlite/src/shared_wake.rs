use crate::shared::opened;
use crate::{SqliteRepositories, WakeTriggerStore};
use application::{
    Clock, DisclosureCardFact, DisclosureTriggerLog, SystemPort, SystemPortError, TriggerWrite,
    WakeTriggerRepository,
};
use domain::{DisclosureAction, DisclosureKey, Timestamp, WakeTrigger};
use std::collections::BTreeMap;
use std::fmt::{self, Debug, Formatter};
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Default)]
pub(crate) struct RecordedWakeActions(Arc<RwLock<BTreeMap<DisclosureKey, DisclosureAction>>>);

impl RecordedWakeActions {
    fn note(&self, key: &DisclosureKey, action: DisclosureAction) {
        let mut actions = match self.0.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let strongest = match actions.get(key) {
            Some(DisclosureAction::WakeAndNotify) => DisclosureAction::WakeAndNotify,
            Some(
                DisclosureAction::Wake | DisclosureAction::Briefing | DisclosureAction::CollectOnly,
            )
            | None => action,
        };
        let _previous = actions.insert(key.clone(), strongest);
    }

    pub(crate) fn action(&self, key: &DisclosureKey) -> Option<DisclosureAction> {
        let actions = match self.0.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        actions.get(key).copied()
    }
}

pub struct SharedWakeTriggers<'a> {
    repositories: &'a SqliteRepositories,
    clock: &'a dyn Clock,
}

impl Debug for SharedWakeTriggers<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedWakeTriggers").finish_non_exhaustive()
    }
}

impl<'a> SharedWakeTriggers<'a> {
    #[must_use]
    pub const fn new(repositories: &'a SqliteRepositories, clock: &'a dyn Clock) -> Self {
        Self {
            repositories,
            clock,
        }
    }
}

const REPOSITORY: SystemPort = SystemPort::Repository;

impl WakeTriggerRepository for SharedWakeTriggers<'_> {
    async fn record(&self, trigger: &WakeTrigger) -> Result<TriggerWrite, SystemPortError> {
        let guard = self.repositories.shared().read().await;
        let database = opened(guard.as_ref(), REPOSITORY)?;
        let written = WakeTriggerStore::new(database, self.clock)
            .record(trigger)
            .await?;
        if let (TriggerWrite::Recorded, WakeTrigger::Disclosure { key, action, .. }) =
            (written, trigger)
        {
            self.repositories.wake_actions().note(key, *action);
        }
        Ok(written)
    }
}

impl DisclosureTriggerLog for SharedWakeTriggers<'_> {
    async fn recorded_since(
        &self,
        since: Timestamp,
    ) -> Result<Vec<DisclosureCardFact>, SystemPortError> {
        let guard = self.repositories.shared().read().await;
        let database = opened(guard.as_ref(), REPOSITORY)?;
        WakeTriggerStore::new(database, self.clock)
            .recorded_since(since)
            .await
    }
}
