use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use application::{ClassifiedError, DisclosureCardLevel, ImportantDisclosureCard, SystemPortError};
use domain::InstrumentId;
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::briefing::kst_iso;
use super::error::{IpcError, IpcErrorKind};
use super::instruments::{HeldName, held_names};
use super::live_telemetry::managed_now_kst;
use super::state::{BoxFuture, ScreenState};
use crate::holdings_link::InstrumentDirectory;

#[cfg(test)]
mod tests;

pub trait DisclosureCardSource: Send + Sync {
    fn cards(
        &self,
        held: Vec<InstrumentId>,
    ) -> BoxFuture<'_, Result<Vec<ImportantDisclosureCard>, SystemPortError>>;
}

#[derive(Clone)]
pub struct ImportantDisclosureIpcState(Arc<dyn DisclosureCardSource>);

impl fmt::Debug for ImportantDisclosureIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ImportantDisclosureIpcState")
    }
}

impl ImportantDisclosureIpcState {
    #[must_use]
    pub fn new(source: Arc<dyn DisclosureCardSource>) -> Self {
        Self(source)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiDisclosureLevel {
    #[serde(rename = "urgent")]
    Urgent,
    #[serde(rename = "high")]
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiImportantDisclosure {
    pub url: String,
    pub symbol: String,
    pub name: String,
    pub title: String,
    pub level: UiDisclosureLevel,
    pub recorded_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiImportantDisclosures {
    pub cards: Vec<UiImportantDisclosure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub checked_at: Option<String>,
}

const fn ui_level(level: DisclosureCardLevel) -> UiDisclosureLevel {
    match level {
        DisclosureCardLevel::Urgent => UiDisclosureLevel::Urgent,
        DisclosureCardLevel::High => UiDisclosureLevel::High,
    }
}

fn to_view(cards: &[ImportantDisclosureCard], held: &[HeldName]) -> UiImportantDisclosures {
    let names: BTreeMap<&InstrumentId, &HeldName> = held
        .iter()
        .map(|entry| (&entry.instrument, entry))
        .collect();
    UiImportantDisclosures {
        cards: cards
            .iter()
            .filter_map(|card| {
                let holder = names.get(card.instrument())?;
                Some(UiImportantDisclosure {
                    url: card.url().as_str().to_owned(),
                    symbol: holder.symbol.as_str().to_owned(),
                    name: holder.name.clone(),
                    title: card.title().as_untrusted_str().to_owned(),
                    level: ui_level(card.level()),
                    recorded_at: kst_iso(card.recorded_at())?,
                })
            })
            .collect(),
        checked_at: None,
    }
}

pub(crate) async fn load_important_disclosures(
    state: &ImportantDisclosureIpcState,
    held: &[HeldName],
) -> Result<UiImportantDisclosures, IpcError> {
    if held.is_empty() {
        return Ok(UiImportantDisclosures {
            cards: Vec::new(),
            checked_at: None,
        });
    }
    let instruments = held.iter().map(|entry| entry.instrument.clone()).collect();
    match state.0.cards(instruments).await {
        Ok(cards) => Ok(to_view(&cards, held)),
        Err(error) => Err(IpcError::from(error.class())),
    }
}

pub(crate) fn expand_held_names(
    held: &[HeldName],
    directory: &InstrumentDirectory,
) -> Vec<HeldName> {
    let mut resolved: BTreeMap<InstrumentId, HeldName> = BTreeMap::new();
    for entry in held {
        let _by_id = resolved
            .entry(entry.instrument.clone())
            .or_insert_with(|| HeldName {
                instrument: entry.instrument.clone(),
                symbol: entry.symbol.clone(),
                name: entry.name.clone(),
            });
        if let Ok(symbol_id) = InstrumentId::try_new(entry.symbol.as_str()) {
            let _by_symbol = resolved
                .entry(symbol_id.clone())
                .or_insert_with(|| HeldName {
                    instrument: symbol_id,
                    symbol: entry.symbol.clone(),
                    name: entry.name.clone(),
                });
        }
    }
    for entry in held {
        for linked in crate::collected_links::linked_instrument_ids(directory, &entry.instrument) {
            let _by_linked = resolved.entry(linked.clone()).or_insert_with(|| HeldName {
                instrument: linked,
                symbol: entry.symbol.clone(),
                name: entry.name.clone(),
            });
        }
    }
    resolved.into_values().collect()
}

#[tauri::command]
#[specta::specta]
pub async fn get_important_disclosures<R: Runtime>(
    app: AppHandle<R>,
) -> Result<UiImportantDisclosures, IpcError> {
    let Some(state) = app
        .try_state::<ImportantDisclosureIpcState>()
        .map(|managed| managed.inner().clone())
    else {
        return Err(IpcError {
            kind: IpcErrorKind::NoData,
        });
    };
    let directory = app
        .try_state::<InstrumentDirectory>()
        .map_or_else(InstrumentDirectory::default, |names| names.inner().clone());
    let screen = app.try_state::<ScreenState>();
    let direct = held_names(screen.as_ref().map(tauri::State::inner), &directory).await;
    let held = expand_held_names(&direct, &directory);
    let mut view = load_important_disclosures(&state, &held).await?;
    view.checked_at = managed_now_kst(&app);
    Ok(view)
}
