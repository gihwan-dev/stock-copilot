use super::{
    AiEffortChoice, AiModelChoice, AiPreferences, AiTask, AiTaskPreference, ClaudeConfigDir,
    ClaudeConfigDirError, ScheduledBudgetPercent,
};

#[test]
fn initial_preferences_cover_every_task_once_with_a_seventy_percent_budget() {
    let initial = AiPreferences::initial();
    assert_eq!(initial.tasks().len(), AiTask::ALL.len());
    assert_eq!(initial.budget(), ScheduledBudgetPercent::Seventy);
    assert_eq!(initial.config_dir(), None);
}

#[test]
fn setting_a_task_replaces_only_that_task_and_restore_fills_missing_tasks() {
    let mut preferences = AiPreferences::initial();
    let chosen = AiTaskPreference {
        task: AiTask::Briefing,
        model: AiModelChoice::Haiku,
        effort: AiEffortChoice::Max,
    };
    preferences.set_task(chosen);
    assert_eq!(
        preferences
            .tasks()
            .iter()
            .filter(|slot| **slot == chosen)
            .count(),
        1
    );
    assert_eq!(preferences.tasks().len(), AiTask::ALL.len());
    let restored = AiPreferences::restore(&[chosen], ScheduledBudgetPercent::Ninety, None);
    assert_eq!(restored.tasks(), preferences.tasks());
    assert_eq!(restored.budget(), ScheduledBudgetPercent::Ninety);
}

#[test]
fn config_dir_must_be_an_absolute_single_line_path() {
    assert_eq!(
        ClaudeConfigDir::try_new(" /Users/me/.claude ")
            .expect("경로")
            .as_str(),
        "/Users/me/.claude"
    );
    assert_eq!(
        ClaudeConfigDir::try_new("relative/path"),
        Err(ClaudeConfigDirError::NotAbsolute)
    );
    assert_eq!(
        ClaudeConfigDir::try_new("/a\nb"),
        Err(ClaudeConfigDirError::InvalidCharacter)
    );
}

#[test]
fn only_tasks_the_user_chose_override_runs_and_purposes_map_to_tasks() {
    let mut preferences = AiPreferences::initial();
    assert_eq!(preferences.chosen(AiTask::Briefing), None);
    assert_eq!(preferences.chosen_tasks(), Vec::new());
    let chosen = AiTaskPreference {
        task: AiTask::Briefing,
        model: AiModelChoice::Opus,
        effort: AiEffortChoice::High,
    };
    preferences.set_task(chosen);
    assert_eq!(preferences.chosen(AiTask::Briefing), Some(chosen));
    assert_eq!(preferences.chosen(AiTask::Chat), None);
    assert_eq!(preferences.chosen_tasks(), vec![chosen]);
    for (purpose, task) in [
        (crate::RunPurpose::Chat, AiTask::Chat),
        (crate::RunPurpose::Estimate, AiTask::Estimate),
        (crate::RunPurpose::ClosingReview, AiTask::Briefing),
        (crate::RunPurpose::ThesisReview, AiTask::DeepResearch),
        (crate::RunPurpose::NewsClassification, AiTask::NewsSummary),
        (crate::RunPurpose::WebCollection, AiTask::Collection),
    ] {
        assert_eq!(AiTask::for_purpose(purpose), task, "{purpose:?}");
    }
}

#[test]
fn every_model_fits_every_task_including_all_antigravity_models() {
    assert_eq!(AiModelChoice::ALL.len(), 8_usize);
    for model in [
        AiModelChoice::GeminiNeon,
        AiModelChoice::GeminiCarbon,
        AiModelChoice::GeminiHydrogen,
    ] {
        assert_eq!(model.provider(), super::AiProviderKind::Antigravity);
    }
    for task in AiTask::ALL {
        for model in AiModelChoice::ALL {
            assert_eq!(
                model.fit_for(task),
                super::TaskModelFit::Allowed,
                "{model:?} {task:?}"
            );
        }
    }
}

#[test]
fn restoring_antigravity_models_on_analysis_tasks_keeps_them_without_moving() {
    let stored = [
        AiTaskPreference {
            task: AiTask::Chat,
            model: AiModelChoice::GeminiNeon,
            effort: AiEffortChoice::Max,
        },
        AiTaskPreference {
            task: AiTask::Briefing,
            model: AiModelChoice::GeminiCarbon,
            effort: AiEffortChoice::Low,
        },
        AiTaskPreference {
            task: AiTask::Collection,
            model: AiModelChoice::GeminiHydrogen,
            effort: AiEffortChoice::Low,
        },
        AiTaskPreference {
            task: AiTask::Estimate,
            model: AiModelChoice::GptSol,
            effort: AiEffortChoice::High,
        },
    ];
    let restored = AiPreferences::restore(&stored, ScheduledBudgetPercent::Seventy, None);
    assert_eq!(restored.stored_choices(), super::StoredChoices::Kept);
    assert_eq!(restored.chosen(AiTask::Chat), stored.first().copied());
    assert_eq!(
        restored.chosen(AiTask::Briefing),
        stored.get(1_usize).copied()
    );
    assert_eq!(
        restored.chosen(AiTask::Collection),
        stored.get(2_usize).copied()
    );
    assert_eq!(
        restored.chosen(AiTask::Estimate),
        stored.get(3_usize).copied()
    );
    for kept in restored.tasks() {
        assert_eq!(
            kept.model.fit_for(kept.task),
            super::TaskModelFit::Allowed,
            "{kept:?}"
        );
    }
}

#[test]
fn setting_an_antigravity_model_on_deep_research_keeps_the_chosen_model() {
    let mut edited = AiPreferences::initial();
    for model in [
        AiModelChoice::GeminiNeon,
        AiModelChoice::GeminiCarbon,
        AiModelChoice::GeminiHydrogen,
    ] {
        edited.set_task(AiTaskPreference {
            task: AiTask::DeepResearch,
            model,
            effort: AiEffortChoice::Medium,
        });
        assert_eq!(
            edited.chosen(AiTask::DeepResearch).map(|kept| kept.model),
            Some(model)
        );
    }
}
