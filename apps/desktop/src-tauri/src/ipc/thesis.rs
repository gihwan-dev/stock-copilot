use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use application::{SystemPortError, ThesisEntryTime, ThesisHistoryTimes, ThesisRepository};
use domain::{
    ClaimId, ClaimVerdict, HistoryAction, InstrumentId, Symbol, Thesis, ThesisOperation,
    ThesisVersion, Timestamp, UserDecision,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime};

use super::briefing::kst_iso;
use super::error::{IpcError, IpcErrorKind};
use super::state::BoxFuture;
use crate::holdings_link::InstrumentDirectory;

#[cfg(test)]
mod decision_tests;
#[cfg(test)]
mod tests;

pub trait ThesisNotes: Send + Sync {
    fn save_decision(
        &self,
        _instrument: InstrumentId,
        _decision: wire::UiThesisDecisionRequest,
    ) -> BoxFuture<'_, Result<(), IpcError>> {
        Box::pin(std::future::ready(Err(error(IpcErrorKind::NoData))))
    }
    fn thesis(
        &self,
        instrument: InstrumentId,
    ) -> BoxFuture<'_, Result<Option<Thesis>, SystemPortError>>;
    fn times(
        &self,
        instrument: InstrumentId,
    ) -> BoxFuture<'_, Result<Vec<ThesisEntryTime>, SystemPortError>>;
}

struct StoredNotes<R, C> {
    writer: tokio::sync::Mutex<()>,
    repository: Arc<R>,
    clock: Arc<C>,
    events: Arc<application::EventBus>,
}

impl<R: ThesisRepository + ThesisHistoryTimes + 'static, C: application::Clock + 'static>
    ThesisNotes for StoredNotes<R, C>
{
    fn save_decision(
        &self,
        instrument: InstrumentId,
        decision: wire::UiThesisDecisionRequest,
    ) -> BoxFuture<'_, Result<(), IpcError>> {
        Box::pin(async move {
            let _writer = self.writer.lock().await;
            let mut thesis = self
                .repository
                .load(&instrument)
                .await
                .map_err(|failure| storage(&failure))?
                .ok_or(error(IpcErrorKind::UserFixable))?;
            decision.apply(&mut thesis)?;
            self.repository
                .store(&instrument, &thesis)
                .await
                .map_err(|failure| storage(&failure))?;
            let recorded = self
                .repository
                .record_times(&instrument, &[thesis.version()], self.clock.now())
                .await;
            let _delivery = self
                .events
                .publish(domain::DomainEvent::ThesisUpdated(instrument));
            recorded.map_err(|failure| storage(&failure))?;
            Ok(())
        })
    }

    fn thesis(
        &self,
        instrument: InstrumentId,
    ) -> BoxFuture<'_, Result<Option<Thesis>, SystemPortError>> {
        Box::pin(async move { ThesisRepository::load(self.repository.as_ref(), &instrument).await })
    }

    fn times(
        &self,
        instrument: InstrumentId,
    ) -> BoxFuture<'_, Result<Vec<ThesisEntryTime>, SystemPortError>> {
        Box::pin(async move { self.repository.entry_times(&instrument).await })
    }
}

#[derive(Clone)]
pub struct ThesisIpcState(Arc<dyn ThesisNotes>);

impl fmt::Debug for ThesisIpcState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ThesisIpcState")
    }
}

impl ThesisIpcState {
    #[must_use]
    pub fn from_repository<
        R: ThesisRepository + ThesisHistoryTimes + 'static,
        C: application::Clock + 'static,
    >(
        repository: Arc<R>,
        clock: Arc<C>,
        events: Arc<application::EventBus>,
    ) -> Self {
        Self(Arc::new(StoredNotes {
            writer: tokio::sync::Mutex::new(()),
            repository,
            clock,
            events,
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(deny_unknown_fields)]
#[specta(skip_attr = "serde")]
pub struct GetThesisRequest {
    pub symbol: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiClaimStatus {
    #[serde(rename = "confirmed")]
    Confirmed,
    #[serde(rename = "needs-review")]
    NeedsReview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiThesisChange {
    #[serde(rename = "claim-added")]
    ClaimAdded,
    #[serde(rename = "claim-judged")]
    ClaimJudged,
    #[serde(rename = "criterion-added")]
    CriterionAdded,
    #[serde(rename = "criterion-judged")]
    CriterionJudged,
    #[serde(rename = "user-confirmed")]
    UserConfirmed,
    #[serde(rename = "user-rejected")]
    UserRejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum UiClaimVerdict {
    #[serde(rename = "intact")]
    Intact,
    #[serde(rename = "weakened")]
    Weakened,
    #[serde(rename = "broken")]
    Broken,
    #[serde(rename = "unverifiable")]
    Unverifiable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiThesisClaim {
    pub id: String,
    pub text: String,
    pub status: UiClaimStatus,
    #[serde(default)]
    pub pending_sequence: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiThesisRevision {
    pub sequence: String,
    pub at: Option<String>,
    pub change: UiThesisChange,
    pub subject: Option<String>,
    pub verdict: Option<UiClaimVerdict>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UiThesisView {
    pub version: String,
    pub claims: Vec<UiThesisClaim>,
    pub history: Vec<UiThesisRevision>,
}

const fn verdict(value: ClaimVerdict) -> UiClaimVerdict {
    match value {
        ClaimVerdict::Intact => UiClaimVerdict::Intact,
        ClaimVerdict::Weakened => UiClaimVerdict::Weakened,
        ClaimVerdict::Broken => UiClaimVerdict::Broken,
        ClaimVerdict::Unverifiable => UiClaimVerdict::Unverifiable,
    }
}

fn statements(thesis: &Thesis) -> BTreeMap<ClaimId, String> {
    let mut known = BTreeMap::new();
    for entry in thesis.history() {
        if let HistoryAction::Change(change) = entry.action()
            && let ThesisOperation::AddClaim(claim) = change.operation()
        {
            let _previous = known.insert(
                claim.id().clone(),
                claim.statement().as_untrusted_str().to_owned(),
            );
        }
    }
    known
}

fn claims(thesis: &Thesis) -> Vec<UiThesisClaim> {
    let mut rows: Vec<UiThesisClaim> = thesis
        .claims()
        .iter()
        .map(|judged| UiThesisClaim {
            id: judged.claim().id().as_str().to_owned(),
            text: judged.claim().statement().as_untrusted_str().to_owned(),
            status: UiClaimStatus::Confirmed,
            pending_sequence: None,
        })
        .collect();
    let known = statements(thesis);
    for entry in thesis.pending() {
        let HistoryAction::Change(change) = entry.action() else {
            continue;
        };
        let sequence = entry.sequence().as_usize().to_string();
        let subject = revision(entry.action(), &known, thesis).1;
        if let ThesisOperation::Judge(id, _) = change.operation()
            && let Some(row) = rows
                .iter_mut()
                .find(|row| row.id == id.as_str() && row.pending_sequence.is_none())
        {
            row.status = UiClaimStatus::NeedsReview;
            row.pending_sequence = Some(sequence);
        } else {
            let id = match change.operation() {
                ThesisOperation::AddClaim(claim) => claim.id().as_str().to_owned(),
                ThesisOperation::Judge(..)
                | ThesisOperation::AddKillCriterion(_)
                | ThesisOperation::JudgeCriterion(..) => format!("pending-{sequence}"),
            };
            rows.push(UiThesisClaim {
                id,
                text: subject.as_deref().unwrap_or("").to_owned(),
                status: UiClaimStatus::NeedsReview,
                pending_sequence: Some(sequence),
            });
        }
    }
    rows
}

fn criterion_subject(criterion: &domain::KillCriterion) -> Option<String> {
    match criterion.kind() {
        domain::CriterionKind::Narrative(text) => Some(text.as_untrusted_str().to_owned()),
        domain::CriterionKind::Machine(_) => None,
    }
}

fn revision(
    action: &HistoryAction,
    known: &BTreeMap<ClaimId, String>,
    thesis: &Thesis,
) -> (UiThesisChange, Option<String>, Option<UiClaimVerdict>) {
    match action {
        HistoryAction::Change(change) => match change.operation() {
            ThesisOperation::AddClaim(claim) => (
                UiThesisChange::ClaimAdded,
                Some(claim.statement().as_untrusted_str().to_owned()),
                None,
            ),
            ThesisOperation::Judge(id, judged) => (
                UiThesisChange::ClaimJudged,
                known.get(id).cloned(),
                Some(verdict(*judged)),
            ),
            ThesisOperation::AddKillCriterion(criterion) => (
                UiThesisChange::CriterionAdded,
                criterion_subject(criterion),
                None,
            ),
            ThesisOperation::JudgeCriterion(id, _) => (
                UiThesisChange::CriterionJudged,
                thesis
                    .kill_criteria()
                    .iter()
                    .find(|item| item.criterion().id() == id)
                    .and_then(|item| criterion_subject(item.criterion())),
                None,
            ),
        },
        HistoryAction::Decision(target, decision, _) => {
            let subject = thesis
                .history()
                .iter()
                .find(|entry| entry.sequence() == *target)
                .and_then(|entry| match entry.action() {
                    HistoryAction::Change(_) => revision(entry.action(), known, thesis).1,
                    HistoryAction::Decision(..) => None,
                });
            (
                match decision {
                    UserDecision::Confirm => UiThesisChange::UserConfirmed,
                    UserDecision::Reject => UiThesisChange::UserRejected,
                },
                subject,
                None,
            )
        }
    }
}

#[must_use]
pub fn to_thesis_view(thesis: &Thesis, times: &[ThesisEntryTime]) -> UiThesisView {
    let known = statements(thesis);
    let recorded: BTreeMap<ThesisVersion, Timestamp> = times
        .iter()
        .map(|time| (time.sequence, time.recorded_at))
        .collect();
    let history = thesis
        .history()
        .iter()
        .rev()
        .map(|entry| {
            let (change, subject, judged) = revision(entry.action(), &known, thesis);
            UiThesisRevision {
                sequence: entry.sequence().as_usize().to_string(),
                at: recorded.get(&entry.sequence()).copied().and_then(kst_iso),
                change,
                subject,
                verdict: judged,
            }
        })
        .collect();
    UiThesisView {
        version: thesis.version().as_usize().to_string(),
        claims: claims(thesis),
        history,
    }
}

const fn error(kind: IpcErrorKind) -> IpcError {
    IpcError { kind }
}

fn storage(failure: &SystemPortError) -> IpcError {
    IpcError::from(application::ClassifiedError::class(failure))
}

pub async fn load_thesis(
    state: &ThesisIpcState,
    directory: &InstrumentDirectory,
    symbol: &Symbol,
) -> Result<UiThesisView, IpcError> {
    let entry = directory.entry(symbol).ok_or(error(IpcErrorKind::NoData))?;
    let instrument = entry.master.row().instrument_id.clone();
    let Some(thesis) = state
        .0
        .thesis(instrument.clone())
        .await
        .map_err(|failure| storage(&failure))?
    else {
        return Ok(UiThesisView {
            version: String::from("0"),
            claims: Vec::new(),
            history: Vec::new(),
        });
    };
    let times = state
        .0
        .times(instrument)
        .await
        .map_err(|failure| storage(&failure))?;
    Ok(to_thesis_view(&thesis, &times))
}

pub async fn get_thesis<R: Runtime>(
    app: AppHandle<R>,
    request: GetThesisRequest,
) -> Result<UiThesisView, IpcError> {
    let symbol =
        Symbol::try_new(&request.symbol).map_err(|_invalid| error(IpcErrorKind::UserFixable))?;
    let state = app
        .try_state::<ThesisIpcState>()
        .map(|managed| managed.inner().clone())
        .ok_or(error(IpcErrorKind::NoData))?;
    let directory = app
        .try_state::<InstrumentDirectory>()
        .map_or_else(InstrumentDirectory::default, |names| names.inner().clone());
    load_thesis(&state, &directory, &symbol).await
}

pub mod wire {
    use super::{
        AppHandle, Deserialize, GetThesisRequest, InstrumentDirectory, IpcError, IpcErrorKind,
        Manager, Runtime, Symbol, ThesisIpcState, ThesisVersion, Type, UiThesisView, error,
    };

    #[derive(Debug, Deserialize, Type)]
    pub enum UiThesisDecisionAction {
        #[serde(rename = "confirm")]
        Confirm,
        #[serde(rename = "reject")]
        Reject,
    }
    #[derive(Debug, Deserialize, Type)]
    #[serde(deny_unknown_fields)]
    #[specta(skip_attr = "serde")]
    pub struct UiThesisDecisionRequest {
        #[serde(default)]
        #[specta(optional)]
        pub base_version: Option<String>,
        pub sequence: String,
        pub action: UiThesisDecisionAction,
    }
    impl UiThesisDecisionRequest {
        pub(super) fn apply(&self, thesis: &mut domain::Thesis) -> Result<(), IpcError> {
            let invalid = error(IpcErrorKind::UserFixable);
            let sequence =
                ThesisVersion::try_new(self.sequence.parse().map_err(|_invalid| invalid)?)
                    .map_err(|_invalid| invalid)?;
            let base = match &self.base_version {
                None => thesis.version(),
                Some(value) => ThesisVersion::try_new(value.parse().map_err(|_invalid| invalid)?)
                    .map_err(|_invalid| invalid)?,
            };
            let label = match self.action {
                UiThesisDecisionAction::Confirm => "사용자 검토 확인",
                UiThesisDecisionAction::Reject => "사용자 검토 제외",
            };
            let reason = domain::UserReason::try_new(
                domain::UntrustedText::try_new(label).map_err(|_invalid| invalid)?,
            )
            .map_err(|_invalid| invalid)?;
            match self.action {
                UiThesisDecisionAction::Confirm => thesis.confirm_by_user(base, sequence, reason),
                UiThesisDecisionAction::Reject => thesis.reject_by_user(base, sequence, reason),
            }
            .map_err(|_invalid| invalid)?;
            Ok(())
        }
    }

    #[derive(Debug, Deserialize, Type)]
    #[serde(deny_unknown_fields)]
    #[specta(skip_attr = "serde")]
    pub struct GetThesisInput {
        pub symbol: String,
        #[serde(default)]
        #[specta(optional)]
        pub decision: Option<UiThesisDecisionRequest>,
    }

    #[tauri::command]
    #[specta::specta]
    pub async fn get_thesis<R: Runtime>(
        app: AppHandle<R>,
        request: GetThesisInput,
    ) -> Result<UiThesisView, IpcError> {
        if let Some(decision) = request.decision {
            let invalid = error(IpcErrorKind::UserFixable);
            let symbol = Symbol::try_new(&request.symbol).map_err(|_invalid| invalid)?;
            let instrument = app
                .try_state::<InstrumentDirectory>()
                .and_then(|names| names.entry(&symbol))
                .ok_or(invalid)?
                .master
                .row()
                .instrument_id
                .clone();
            let state = app
                .try_state::<ThesisIpcState>()
                .ok_or(error(IpcErrorKind::NoData))?;
            state.0.save_decision(instrument, decision).await?;
        }
        super::get_thesis(
            app,
            GetThesisRequest {
                symbol: request.symbol,
            },
        )
        .await
    }
}
