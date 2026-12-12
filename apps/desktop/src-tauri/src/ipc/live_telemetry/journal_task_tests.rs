use scheduler::ScheduledJobId;

use super::{UiTelemetryTaskKind, task_detail_for_job, task_kind_for_job};

#[test]
fn journal_review_shows_as_its_own_task_and_not_as_a_briefing() {
    assert_eq!(
        task_kind_for_job(ScheduledJobId::JournalReview),
        UiTelemetryTaskKind::JournalReview
    );
    assert_eq!(task_detail_for_job(ScheduledJobId::JournalReview), None);
    assert_eq!(
        serde_json::to_value(UiTelemetryTaskKind::JournalReview).expect("직렬화"),
        serde_json::json!("journal-review")
    );
    assert_eq!(
        task_kind_for_job(ScheduledJobId::WeeklyReview),
        UiTelemetryTaskKind::Briefing
    );
}
