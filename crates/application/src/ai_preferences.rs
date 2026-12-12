use std::collections::BTreeSet;
use std::future::Future;

use crate::RunPurpose;

use crate::{SystemPortError, WriteCompleted};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AiTask {
    Chat,
    Estimate,
    DeepResearch,
    Briefing,
    NewsSummary,
    Collection,
}

impl AiTask {
    #[must_use]
    pub const fn for_purpose(purpose: RunPurpose) -> Self {
        match purpose {
            RunPurpose::Chat => Self::Chat,
            RunPurpose::Estimate
            | RunPurpose::CandidateDiscovery
            | RunPurpose::PairedComparison => Self::Estimate,
            RunPurpose::DeepResearch | RunPurpose::ThesisReview | RunPurpose::ClaimVerification => {
                Self::DeepResearch
            }
            RunPurpose::MorningBriefing
            | RunPurpose::IntradayMonitoring
            | RunPurpose::ClosingReview
            | RunPurpose::UsMarketCheck
            | RunPurpose::WeeklyReview
            | RunPurpose::JournalReview => Self::Briefing,
            RunPurpose::NewsClassification | RunPurpose::NewsSummary => Self::NewsSummary,
            RunPurpose::WebCollection => Self::Collection,
        }
    }

    pub const ALL: [Self; 6] = [
        Self::Chat,
        Self::Estimate,
        Self::DeepResearch,
        Self::Briefing,
        Self::NewsSummary,
        Self::Collection,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProviderKind {
    Claude,
    Codex,
    Antigravity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiModelChoice {
    Opus,
    Sonnet,
    Haiku,
    GptSol,
    GptLuna,
    GeminiNeon,
    GeminiCarbon,
    GeminiHydrogen,
}

impl AiModelChoice {
    pub const ALL: [Self; 8] = [
        Self::Opus,
        Self::Sonnet,
        Self::Haiku,
        Self::GptSol,
        Self::GptLuna,
        Self::GeminiNeon,
        Self::GeminiCarbon,
        Self::GeminiHydrogen,
    ];

    #[must_use]
    pub const fn provider(self) -> AiProviderKind {
        match self {
            Self::Opus | Self::Sonnet | Self::Haiku => AiProviderKind::Claude,
            Self::GptSol | Self::GptLuna => AiProviderKind::Codex,
            Self::GeminiNeon | Self::GeminiCarbon | Self::GeminiHydrogen => {
                AiProviderKind::Antigravity
            }
        }
    }

    #[must_use]
    pub const fn fit_for(self, task: AiTask) -> TaskModelFit {
        match (self.provider(), task) {
            (
                AiProviderKind::Claude | AiProviderKind::Codex | AiProviderKind::Antigravity,
                AiTask::Chat
                | AiTask::Estimate
                | AiTask::DeepResearch
                | AiTask::Briefing
                | AiTask::NewsSummary
                | AiTask::Collection,
            ) => TaskModelFit::Allowed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskModelFit {
    Allowed,
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiEffortChoice {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduledBudgetPercent {
    Fifty,
    Sixty,
    Seventy,
    Eighty,
    Ninety,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiTaskPreference {
    pub task: AiTask,
    pub model: AiModelChoice,
    pub effort: AiEffortChoice,
}

impl AiTaskPreference {
    #[must_use]
    pub const fn fitted(self) -> Self {
        match self.model.fit_for(self.task) {
            TaskModelFit::Allowed => self,
            TaskModelFit::Refused => Self {
                task: self.task,
                model: default_task(self.task).model,
                effort: self.effort,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaudeConfigDirError {
    NotAbsolute,
    TooLong,
    InvalidCharacter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeConfigDir(String);

impl ClaudeConfigDir {
    pub fn try_new(value: &str) -> Result<Self, ClaudeConfigDirError> {
        let trimmed = value.trim();
        if !trimmed.starts_with('/') {
            return Err(ClaudeConfigDirError::NotAbsolute);
        }
        if trimmed.len() > 1024 {
            return Err(ClaudeConfigDirError::TooLong);
        }
        if trimmed
            .chars()
            .any(|character| character.is_control() || character == ';')
        {
            return Err(ClaudeConfigDirError::InvalidCharacter);
        }
        Ok(Self(trimmed.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredChoices {
    Kept,
    Moved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiPreferences {
    tasks: Vec<AiTaskPreference>,
    chosen: BTreeSet<AiTask>,
    budget: ScheduledBudgetPercent,
    config_dir: Option<ClaudeConfigDir>,
    stored: StoredChoices,
}

const fn default_task(task: AiTask) -> AiTaskPreference {
    let (model, effort) = match task {
        AiTask::Chat => (AiModelChoice::Opus, AiEffortChoice::Medium),
        AiTask::Estimate | AiTask::DeepResearch => (AiModelChoice::Opus, AiEffortChoice::High),
        AiTask::Briefing => (AiModelChoice::Sonnet, AiEffortChoice::Medium),
        AiTask::NewsSummary | AiTask::Collection => (AiModelChoice::Haiku, AiEffortChoice::Low),
    };
    AiTaskPreference {
        task,
        model,
        effort,
    }
}

impl AiPreferences {
    #[must_use]
    pub fn initial() -> Self {
        Self {
            tasks: AiTask::ALL.into_iter().map(default_task).collect(),
            chosen: BTreeSet::new(),
            budget: ScheduledBudgetPercent::Seventy,
            config_dir: None,
            stored: StoredChoices::Kept,
        }
    }

    #[must_use]
    pub fn restore(
        tasks: &[AiTaskPreference],
        budget: ScheduledBudgetPercent,
        config_dir: Option<ClaudeConfigDir>,
    ) -> Self {
        let mut restored = Self {
            tasks: AiTask::ALL.into_iter().map(default_task).collect(),
            chosen: BTreeSet::new(),
            budget,
            config_dir,
            stored: StoredChoices::Kept,
        };
        for preference in tasks {
            if preference.fitted() != *preference {
                restored.stored = StoredChoices::Moved;
            }
            restored.set_task(*preference);
        }
        restored
    }

    #[must_use]
    pub const fn stored_choices(&self) -> StoredChoices {
        self.stored
    }

    #[must_use]
    pub fn settled(mut self) -> Self {
        self.stored = StoredChoices::Kept;
        self
    }

    #[must_use]
    pub fn tasks(&self) -> &[AiTaskPreference] {
        &self.tasks
    }

    #[must_use]
    pub const fn budget(&self) -> ScheduledBudgetPercent {
        self.budget
    }

    #[must_use]
    pub const fn config_dir(&self) -> Option<&ClaudeConfigDir> {
        self.config_dir.as_ref()
    }

    #[must_use]
    pub fn chosen(&self, task: AiTask) -> Option<AiTaskPreference> {
        if !self.chosen.contains(&task) {
            return None;
        }
        self.tasks.iter().find(|slot| slot.task == task).copied()
    }

    #[must_use]
    pub fn chosen_tasks(&self) -> Vec<AiTaskPreference> {
        AiTask::ALL
            .into_iter()
            .filter_map(|task| self.chosen(task))
            .collect()
    }

    pub fn set_task(&mut self, preference: AiTaskPreference) {
        let fitted = preference.fitted();
        let _first = self.chosen.insert(fitted.task);
        for slot in &mut self.tasks {
            if slot.task == fitted.task {
                *slot = fitted;
            }
        }
    }

    pub const fn set_budget(&mut self, budget: ScheduledBudgetPercent) {
        self.budget = budget;
    }

    pub fn set_config_dir(&mut self, config_dir: Option<ClaudeConfigDir>) {
        self.config_dir = config_dir;
    }
}

pub trait AiPreferencesRepository: Send + Sync {
    fn load_ai_preferences(
        &self,
    ) -> impl Future<Output = Result<Option<AiPreferences>, SystemPortError>> + Send;
    fn store_ai_preferences(
        &self,
        preferences: &AiPreferences,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;
}

#[cfg(test)]
mod tests;
