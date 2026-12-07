use std::fmt;
use std::sync::Arc;

use application::{
    Clock, ExecutionLink, RecordSignalExecution, SignalRepository, SignalResponseRepository,
};
use domain::ProposalId;

use crate::ipc::order_approval::SubmittedProposalFollowUp;
use crate::ipc::state::BoxFuture;
use crate::signal_flow::ProposalInstruments;

#[cfg(test)]
mod tests;

pub struct SignalExecutionRecorder<R, C> {
    repository: Arc<R>,
    clock: Arc<C>,
    proposals: Arc<dyn ProposalInstruments>,
}

impl<R, C> fmt::Debug for SignalExecutionRecorder<R, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignalExecutionRecorder")
    }
}

impl<R, C> SignalExecutionRecorder<R, C> {
    #[must_use]
    pub fn new(repository: Arc<R>, clock: Arc<C>, proposals: Arc<dyn ProposalInstruments>) -> Self {
        Self {
            repository,
            clock,
            proposals,
        }
    }
}

impl<R, C> SignalExecutionRecorder<R, C>
where
    R: SignalRepository + SignalResponseRepository + 'static,
    C: Clock + 'static,
{
    pub async fn record(&self, proposal: ProposalId) -> &'static str {
        let instrument = match self.proposals.instrument_of(&proposal).await {
            Ok(Some(found)) => found,
            Ok(None) => return "unlinked",
            Err(_unreadable) => return "failed",
        };
        match RecordSignalExecution::new(self.repository.as_ref(), self.clock.as_ref())
            .execute(&instrument, proposal)
            .await
        {
            Ok(ExecutionLink::Recorded) => "recorded",
            Ok(ExecutionLink::AlreadyRecorded) => "already_recorded",
            Ok(ExecutionLink::NoLinkedSignal) => "unlinked",
            Err(_failed) => "failed",
        }
    }
}

impl<R, C> SubmittedProposalFollowUp for SignalExecutionRecorder<R, C>
where
    R: SignalRepository + SignalResponseRepository + 'static,
    C: Clock + 'static,
{
    fn submitted(&self, proposal: ProposalId) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let detail = self.record(proposal).await;
            crate::estimate_flow::record_estimate_note("signal_response", detail, 1);
        })
    }
}
