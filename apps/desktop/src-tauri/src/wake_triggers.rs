use crate::holdings_link::InstrumentDirectory;
use crate::ipc::important_disclosures::DisclosureCardSource;
use crate::ipc::instruments::{InstrumentsIpcState, held_instrument_ids, held_quotes};
use crate::ipc::state::{BoxFuture, ScreenState};
use crate::platform::notifier::{DisclosureUrgency, DisclosureUrgencyLookup};
use crate::ports::{PortTypes, Ports};
use application::{
    Clock, DailyMove, EventBus, GetImportantDisclosureCards, ImportantDisclosureCard,
    LinkedArrival, NewsBurstWindow, NewsDataSettingsRepository, RecordArrivalTriggers,
    RecordWakeTriggers, SystemPortError, WakeTriggerOutcome,
};
use domain::{DisclosureAction, DisclosureKey, HoldingStatus, InstrumentId};
use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};
use store_sqlite::SqliteRepositories;
use tauri::{AppHandle, Manager, Runtime};

#[derive(Debug, Default)]
pub struct ArrivalLog(RwLock<Vec<LinkedArrival>>);

impl ArrivalLog {
    pub fn record(&self, arrival: LinkedArrival) {
        match self.0.write() {
            Ok(mut guard) => guard.push(arrival),
            Err(poisoned) => poisoned.into_inner().push(arrival),
        }
    }

    #[must_use]
    pub fn arrivals(&self) -> Vec<LinkedArrival> {
        match self.0.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }
}

const PENDING_ARRIVALS: usize = 500;

#[derive(Debug, Default)]
pub struct WakeTriggerHub {
    news: tokio::sync::Mutex<NewsBurstWindow>,
    pending: tokio::sync::Mutex<Vec<LinkedArrival>>,
}

pub struct TriggerInputs<'a> {
    pub repositories: &'a SqliteRepositories,
    pub clock: &'a dyn Clock,
    pub events: &'a EventBus,
}

impl std::fmt::Debug for TriggerInputs<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TriggerInputs").finish_non_exhaustive()
    }
}

async fn thresholds(
    repositories: &SqliteRepositories,
) -> Result<domain::WakeThresholds, SystemPortError> {
    Ok(NewsDataSettingsRepository::load(repositories)
        .await?
        .map_or_else(domain::WakeThresholds::default, |settings| settings.wake()))
}

impl WakeTriggerHub {
    pub async fn record_arrivals(
        &self,
        inputs: &TriggerInputs<'_>,
        arrivals: &[LinkedArrival],
        held: &BTreeSet<InstrumentId>,
    ) -> Result<Vec<WakeTriggerOutcome>, SystemPortError> {
        let mut pending = self.pending.lock().await;
        let mut batch = pending.clone();
        pending.clear();
        batch.extend(arrivals.iter().cloned());
        if batch.is_empty() {
            return Ok(Vec::new());
        }
        let recorded = self.record_batch(inputs, &batch, held).await;
        if recorded.is_err() {
            let dropped = batch.len().saturating_sub(PENDING_ARRIVALS);
            if dropped > 0 {
                crate::diagnostics_log::record(&application::DiagnosticEvent::WakeArrivalsDropped(
                    u32::try_from(dropped).map_or(
                        application::CollectedCount::new(u32::MAX),
                        application::CollectedCount::new,
                    ),
                ));
            }
            pending.extend(batch.into_iter().skip(dropped));
        }
        recorded
    }

    async fn record_batch(
        &self,
        inputs: &TriggerInputs<'_>,
        arrivals: &[LinkedArrival],
        held: &BTreeSet<InstrumentId>,
    ) -> Result<Vec<WakeTriggerOutcome>, SystemPortError> {
        let now = inputs.clock.now();
        let recent = self.news.lock().await.observe(arrivals, now);
        let repository = inputs.repositories.wake_triggers(inputs.clock);
        let record = RecordArrivalTriggers {
            triggers: RecordWakeTriggers {
                repository: &repository,
                events: inputs.events,
            },
            thresholds: thresholds(inputs.repositories).await?,
        };
        let mut outcomes = record.disclosures(arrivals, held).await?;
        outcomes.extend(record.news(&recent, now).await?);
        Ok(outcomes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceMoveInput {
    pub instrument: InstrumentId,
    pub prices: DailyMove,
}

pub async fn record_price_moves(
    inputs: &TriggerInputs<'_>,
    moves: &[PriceMoveInput],
) -> Result<Vec<WakeTriggerOutcome>, SystemPortError> {
    if moves.is_empty() {
        return Ok(Vec::new());
    }
    let repository = inputs.repositories.wake_triggers(inputs.clock);
    let triggers = RecordWakeTriggers {
        repository: &repository,
        events: inputs.events,
    };
    let limits = thresholds(inputs.repositories).await?;
    let mut outcomes = Vec::new();
    for moved in moves {
        outcomes.push(
            triggers
                .price_move_with(&moved.instrument, HoldingStatus::Held, moved.prices, limits)
                .await?,
        );
    }
    Ok(outcomes)
}

fn directory<R: Runtime>(app: &AppHandle<R>) -> InstrumentDirectory {
    app.try_state::<InstrumentDirectory>()
        .map_or_else(InstrumentDirectory::default, |names| names.inner().clone())
}

pub async fn held_instruments<R: Runtime>(app: &AppHandle<R>) -> BTreeSet<InstrumentId> {
    let screen = app.try_state::<ScreenState>();
    let dir = directory(app);
    held_instrument_ids(screen.as_ref().map(tauri::State::inner), &dir)
        .await
        .into_iter()
        .flat_map(|id| crate::collected_links::linked_instrument_ids(&dir, &id))
        .collect()
}

pub async fn record_app_arrivals<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    repositories: &SqliteRepositories,
    arrivals: &[LinkedArrival],
) {
    let (Some(hub), Some(ports)) = (
        app.try_state::<Arc<WakeTriggerHub>>(),
        app.try_state::<Ports<P>>(),
    ) else {
        return;
    };
    let held = held_instruments(app).await;
    let inputs = TriggerInputs {
        repositories,
        clock: ports.clock.as_ref(),
        events: &ports.events,
    };
    report(&hub.record_arrivals(&inputs, arrivals, &held).await);
}

pub async fn record_app_price_moves<R: Runtime, P: PortTypes>(app: &AppHandle<R>) {
    let (Some(state), Some(repositories), Some(ports)) = (
        app.try_state::<InstrumentsIpcState>(),
        app.try_state::<Arc<SqliteRepositories>>(),
        app.try_state::<Ports<P>>(),
    ) else {
        return;
    };
    let screen = app.try_state::<ScreenState>();
    let moves: Vec<PriceMoveInput> = held_quotes(
        state.inner(),
        screen.as_ref().map(tauri::State::inner),
        &directory(app),
    )
    .await
    .into_iter()
    .map(|quote| PriceMoveInput {
        instrument: quote.instrument,
        prices: DailyMove {
            previous_close: quote.previous_close,
            current: quote.current,
        },
    })
    .collect();
    let inputs = TriggerInputs {
        repositories: repositories.as_ref(),
        clock: ports.clock.as_ref(),
        events: &ports.events,
    };
    report(&record_price_moves(&inputs, &moves).await);
}

fn report(recorded: &Result<Vec<WakeTriggerOutcome>, SystemPortError>) {
    if let Err(error) = recorded {
        crate::diagnostics_log::record(&application::DiagnosticEvent::WakeTriggerFailed(
            error.failure(),
        ));
    }
}

#[derive(Debug, Clone)]
pub struct StoredTriggerUrgency {
    repositories: Arc<SqliteRepositories>,
    notified: Arc<RwLock<BTreeSet<DisclosureKey>>>,
}

impl StoredTriggerUrgency {
    #[must_use]
    pub fn new(repositories: Arc<SqliteRepositories>) -> Self {
        Self {
            repositories,
            notified: Arc::default(),
        }
    }

    fn first_notice(&self, key: &DisclosureKey) -> DisclosureUrgency {
        let mut notified = match self.notified.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if notified.insert(key.clone()) {
            DisclosureUrgency::Urgent
        } else {
            DisclosureUrgency::NonUrgent
        }
    }
}

impl DisclosureUrgencyLookup for StoredTriggerUrgency {
    fn urgency(&self, key: &DisclosureKey) -> DisclosureUrgency {
        match self.repositories.recorded_disclosure_action(key) {
            Some(DisclosureAction::WakeAndNotify) => self.first_notice(key),
            Some(
                DisclosureAction::Wake | DisclosureAction::Briefing | DisclosureAction::CollectOnly,
            )
            | None => DisclosureUrgency::NonUrgent,
        }
    }
}

#[derive(Debug)]
pub struct StoredDisclosureCards<C> {
    pub repositories: Arc<SqliteRepositories>,
    pub clock: Arc<C>,
}

impl<C: Clock + 'static> DisclosureCardSource for StoredDisclosureCards<C> {
    fn cards(
        &self,
        held: Vec<InstrumentId>,
    ) -> BoxFuture<'_, Result<Vec<ImportantDisclosureCard>, SystemPortError>> {
        Box::pin(async move {
            let log = self.repositories.wake_triggers(self.clock.as_ref());
            GetImportantDisclosureCards {
                log: &log,
                clock: self.clock.as_ref(),
            }
            .execute(&held)
            .await
        })
    }
}
