use crate::types::ScheduledJobId;
use std::collections::BTreeMap;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualWait {
    Busy,
    Limit,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobActivity {
    Idle,
    Queued,
    Waiting(ManualWait),
    Running,
}

impl JobActivity {
    #[must_use]
    pub const fn is_requested(self) -> bool {
        match self {
            Self::Queued | Self::Waiting(_) => true,
            Self::Idle | Self::Running => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualRunRequest {
    Accepted,
    AlreadyActive,
    UnknownJob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualRunCancel {
    Cancelled,
    NotWaiting,
    UnknownJob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManualStep {
    Taken,
    Withdrawn,
}

type Board = BTreeMap<ScheduledJobId, JobActivity>;

#[derive(Debug, Default)]
pub struct JobActivityBoard {
    jobs: RwLock<Board>,
}

impl JobActivityBoard {
    #[must_use]
    pub fn new<I: IntoIterator<Item = ScheduledJobId>>(ids: I) -> Self {
        Self {
            jobs: RwLock::new(ids.into_iter().map(|id| (id, JobActivity::Idle)).collect()),
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, Board> {
        match self.jobs.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn write(&self) -> RwLockWriteGuard<'_, Board> {
        match self.jobs.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> Vec<(ScheduledJobId, JobActivity)> {
        self.read()
            .iter()
            .map(|(id, activity)| (*id, *activity))
            .collect()
    }

    #[must_use]
    pub fn activity_of(&self, id: ScheduledJobId) -> Option<JobActivity> {
        self.read().get(&id).copied()
    }

    #[must_use]
    pub fn request(&self, id: ScheduledJobId) -> ManualRunRequest {
        let mut jobs = self.write();
        match jobs.get_mut(&id) {
            None => ManualRunRequest::UnknownJob,
            Some(activity) => match *activity {
                JobActivity::Idle => {
                    *activity = JobActivity::Queued;
                    ManualRunRequest::Accepted
                }
                JobActivity::Queued | JobActivity::Waiting(_) | JobActivity::Running => {
                    ManualRunRequest::AlreadyActive
                }
            },
        }
    }

    #[must_use]
    pub fn cancel(&self, id: ScheduledJobId) -> ManualRunCancel {
        let mut jobs = self.write();
        match jobs.get_mut(&id) {
            None => ManualRunCancel::UnknownJob,
            Some(activity) => match *activity {
                JobActivity::Waiting(_) => {
                    *activity = JobActivity::Idle;
                    ManualRunCancel::Cancelled
                }
                JobActivity::Idle | JobActivity::Queued | JobActivity::Running => {
                    ManualRunCancel::NotWaiting
                }
            },
        }
    }

    pub(crate) fn advance_requested(&self, id: ScheduledJobId, next: JobActivity) -> ManualStep {
        let mut jobs = self.write();
        match jobs.get_mut(&id) {
            Some(activity) if activity.is_requested() => {
                *activity = next;
                ManualStep::Taken
            }
            Some(_) | None => ManualStep::Withdrawn,
        }
    }

    pub(crate) fn set(&self, id: ScheduledJobId, next: JobActivity) {
        if let Some(activity) = self.write().get_mut(&id) {
            *activity = next;
        }
    }
}
