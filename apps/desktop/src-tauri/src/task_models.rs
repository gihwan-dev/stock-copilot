use application::{
    AiEffortChoice, AiModelChoice, AiPreferences, AiProviderKind, AiTask, ModelName,
    ModelSelection, ReasoningEffort, RunSpec,
};

#[cfg(test)]
mod tests;

const OPUS: &str = "claude-opus-5-5";
const SONNET: &str = "claude-sonnet-5-5";
const HAIKU: &str = "claude-haiku-5-5";
const GPT_SOL: &str = "gpt-6.1-sol";
const GPT_LUNA: &str = "gpt-6-luna";
const GEMINI_NEON: &str = "gemini-4-neon";
const GEMINI_CARBON: &str = "gemini-4-carbon";
const GEMINI_HYDROGEN: &str = "gemini-4-hydrogen";

fn model(choice: AiModelChoice) -> Option<ModelSelection> {
    let name = match choice {
        AiModelChoice::Opus => OPUS,
        AiModelChoice::Sonnet => SONNET,
        AiModelChoice::Haiku => HAIKU,
        AiModelChoice::GptSol => GPT_SOL,
        AiModelChoice::GptLuna => GPT_LUNA,
        AiModelChoice::GeminiNeon => GEMINI_NEON,
        AiModelChoice::GeminiCarbon => GEMINI_CARBON,
        AiModelChoice::GeminiHydrogen => GEMINI_HYDROGEN,
    };
    ModelName::try_new(name).ok().map(ModelSelection::Named)
}

#[must_use]
pub fn provider_for_model(selection: &ModelSelection) -> Option<AiProviderKind> {
    match selection {
        ModelSelection::Named(name) => {
            let text = name.as_str();
            if text.starts_with("gpt-") {
                Some(AiProviderKind::Codex)
            } else if text.starts_with("gemini-") {
                Some(AiProviderKind::Antigravity)
            } else {
                Some(AiProviderKind::Claude)
            }
        }
        ModelSelection::Default | ModelSelection::Highest | ModelSelection::Fast => None,
    }
}

#[must_use]
pub fn provider_for(preferences: &AiPreferences, spec: &RunSpec) -> AiProviderKind {
    let task = AiTask::for_purpose(spec.purpose());
    if task == AiTask::Chat
        && let Some(explicit) = provider_for_model(spec.model())
    {
        return explicit;
    }
    preferences
        .chosen(task)
        .map_or(AiProviderKind::Claude, |chosen| chosen.model.provider())
}

const fn effort(choice: AiEffortChoice) -> ReasoningEffort {
    match choice {
        AiEffortChoice::Low => ReasoningEffort::Low,
        AiEffortChoice::Medium => ReasoningEffort::Medium,
        AiEffortChoice::High => ReasoningEffort::High,
        AiEffortChoice::XHigh => ReasoningEffort::XHigh,
        AiEffortChoice::Max => ReasoningEffort::Max,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedChatSettings {
    pub provider: AiProviderKind,
    pub model: ModelSelection,
    pub effort: ReasoningEffort,
    pub config_dir: Option<std::path::PathBuf>,
}

#[must_use]
pub fn resolve_chat_settings(
    preferences: &AiPreferences,
    requested_model: &ModelSelection,
    requested_effort: ReasoningEffort,
) -> ResolvedChatSettings {
    let chosen = preferences.chosen(AiTask::Chat);
    let provider = provider_for_model(requested_model)
        .unwrap_or_else(|| chosen.map_or(AiProviderKind::Claude, |item| item.model.provider()));
    let resolved_model = match requested_model {
        ModelSelection::Default => chosen
            .and_then(|item| model(item.model))
            .unwrap_or_else(|| requested_model.clone()),
        ModelSelection::Highest | ModelSelection::Fast | ModelSelection::Named(_) => {
            requested_model.clone()
        }
    };
    let resolved_effort = match requested_effort {
        ReasoningEffort::Default => chosen.map_or(requested_effort, |item| effort(item.effort)),
        ReasoningEffort::Low
        | ReasoningEffort::Medium
        | ReasoningEffort::High
        | ReasoningEffort::XHigh
        | ReasoningEffort::Max => requested_effort,
    };
    let config_dir = match provider {
        AiProviderKind::Claude => preferences
            .config_dir()
            .map(|dir| std::path::PathBuf::from(dir.as_str())),
        AiProviderKind::Codex | AiProviderKind::Antigravity => None,
    };
    ResolvedChatSettings {
        provider,
        model: resolved_model,
        effort: resolved_effort,
        config_dir,
    }
}

#[must_use]
pub fn apply_resolved_chat_settings(settings: &ResolvedChatSettings, spec: &RunSpec) -> RunSpec {
    RunSpec::new(
        spec.id().clone(),
        spec.input().clone(),
        settings.model.clone(),
        settings.effort,
        spec.purpose(),
    )
    .with_reply_shape(spec.reply_shape())
}

#[must_use]
pub fn tuned(preferences: &AiPreferences, spec: RunSpec) -> RunSpec {
    let task = AiTask::for_purpose(spec.purpose());
    let Some(chosen) = preferences.chosen(task) else {
        return spec;
    };
    let caller_picked_model = task == AiTask::Chat && *spec.model() != ModelSelection::Default;
    let caller_picked_effort = task == AiTask::Chat && spec.effort() != ReasoningEffort::Default;
    let selection = if caller_picked_model {
        spec.model().clone()
    } else {
        model(chosen.model).unwrap_or_else(|| spec.model().clone())
    };
    let strength = if caller_picked_effort {
        spec.effort()
    } else {
        effort(chosen.effort)
    };
    RunSpec::new(
        spec.id().clone(),
        spec.input().clone(),
        selection,
        strength,
        spec.purpose(),
    )
    .with_reply_shape(spec.reply_shape())
}
