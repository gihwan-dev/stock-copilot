use super::{OrderPrerequisiteObserver, SubmittedProposalFollowUp};
use domain::ProposalId;
use std::{collections::BTreeSet, sync::Arc};
use tokio::sync::Mutex;

#[derive(Default, Clone)]
pub struct SubmissionCompletion {
    pub(super) follow_up: Option<Arc<dyn SubmittedProposalFollowUp>>,
    pub(super) prerequisites: Option<Arc<dyn OrderPrerequisiteObserver>>,
    completed: Arc<Mutex<BTreeSet<ProposalId>>>,
}

impl SubmissionCompletion {
    #[must_use]
    pub fn new(
        follow_up: Arc<dyn SubmittedProposalFollowUp>,
        prerequisites: Arc<dyn OrderPrerequisiteObserver>,
    ) -> Self {
        Self {
            follow_up: Some(follow_up),
            prerequisites: Some(prerequisites),
            ..Self::default()
        }
    }

    pub async fn submitted(&self, proposal: ProposalId) {
        let mut completed = self.completed.lock().await;
        if completed.contains(&proposal) {
            return;
        }
        if let Some(follow_up) = &self.follow_up {
            follow_up.submitted(proposal.clone()).await;
        }
        if let Some(observer) = &self.prerequisites {
            observer.on_cleared().await;
        }
        completed.insert(proposal);
    }
}

impl std::fmt::Debug for SubmissionCompletion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SubmissionCompletion")
    }
}
