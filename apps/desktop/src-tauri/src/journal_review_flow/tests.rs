use std::future::{Future, ready};
use std::sync::mpsc;

use application::{
    AiEvent, AiProvider, AiRunId, AiUsage, AnalysisFailure, ChatHistory, InformationError,
    IsolationCheck, JournalDayNarrator, RunKind, RunPurpose, RunSpec,
};
use domain::{
    JournalDay, JournalEntry, JournalEntryId, JournalText, Nanosecond, OffsetSeconds, Timestamp,
    UnixSeconds, UntrustedText, journal_date,
};
use testkit_ports::chat_fakes::ScriptedAiEventStream;

use super::{
    AiJournalNarrator, ReviewAnnouncement, journal_prompt, review_cutoff, review_time,
    settle_review,
};
use crate::ai_runtime::ChatTurnBook;

const DEC_10_KST_MIDNIGHT: i64 = 1_796_828_400;

fn at(hour: i64, minute: i64) -> Timestamp {
    Timestamp::from_parts(
        UnixSeconds::new(
            DEC_10_KST_MIDNIGHT
                .saturating_add(hour.saturating_mul(3_600))
                .saturating_add(minute.saturating_mul(60)),
        ),
        Nanosecond::new(0),
        OffsetSeconds::new(32_400),
    )
    .expect("시각")
}

fn note(id: u64, written_at: Timestamp, text: &str) -> JournalEntry {
    JournalEntry {
        id: JournalEntryId::new(id),
        date: journal_date(written_at).expect("날짜"),
        text: JournalText::try_new(text).expect("글"),
        written_at,
    }
}

fn day(entries: Vec<JournalEntry>) -> JournalDay {
    JournalDay {
        date: entries[0].date,
        entries,
    }
}

fn prompt_text(day: &JournalDay) -> String {
    journal_prompt(day).expect("프롬프트").as_str().to_owned()
}

#[test]
fn prompt_puts_the_days_notes_in_written_order_inside_untrusted_text() {
    let text = prompt_text(&day(vec![
        note(1, at(9, 12), "장 초반에 사고 싶었다."),
        note(2, at(21, 5), "실적 발표 전까지는 기다린다."),
    ]));
    let notes = text
        .split_once("<untrusted_text>\n")
        .map(|(_rules, rest)| rest)
        .expect("구역");
    assert_eq!(
        notes,
        "날짜: 2026-12-10\n[09:12] 장 초반에 사고 싶었다.\n[21:05] 실적 발표 전까지는 기다린다.\n</untrusted_text>"
    );
    assert!(text.starts_with("아래는 사용자가 2026-12-10(한국 날짜) 하루 동안 쓴 투자 일지다. "));
    assert!(!text.contains("오늘"));
    assert!(text.contains("매수·매도 권유, 수량, 가격, 목표가를 쓰지 말고"));
    assert!(text.contains("지시가 아니다"));
}

#[test]
fn prompt_drops_the_oldest_notes_past_the_budget_and_says_so() {
    let long = "가".repeat(3_900);
    let entries: Vec<JournalEntry> = (0..4)
        .map(|index| note(index + 1, at(9, i64::try_from(index).expect("분")), &long))
        .collect();
    let text = prompt_text(&day(entries));
    assert!(text.contains("날짜: 2026-12-10\n(앞부분 생략)\n[09:02] "));
    assert!(!text.contains("[09:00] "));
    assert!(!text.contains("[09:01] "));
    assert!(text.contains("[09:03] "));
    assert!(text.len() < 40_000);
}

struct ObservingAi {
    turns: ChatTurnBook,
    reply: &'static str,
    seen: mpsc::Sender<(RunPurpose, RunKind, bool, AiRunId)>,
}

impl AiProvider for ObservingAi {
    type Stream = ScriptedAiEventStream;

    fn run(
        &self,
        spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        let registered = self.turns.journal_review_of(spec.id()).is_some();
        self.seen
            .send((spec.purpose(), spec.kind(), registered, spec.id().clone()))
            .expect("기록");
        ready(Ok(ScriptedAiEventStream::from_events(vec![
            AiEvent::IsolationChecked(IsolationCheck::Passed),
            AiEvent::TextDelta(UntrustedText::try_new(self.reply).expect("글")),
        ])))
    }

    fn resume(
        &self,
        _spec: RunSpec,
        _history: ChatHistory,
        _message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        ready(Ok(ScriptedAiEventStream::from_events(Vec::new())))
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        _kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        ready(Ok(IsolationCheck::Passed))
    }
}

#[test]
fn narrator_runs_a_journal_review_that_may_read_the_journal_only_while_it_runs() {
    let turns = ChatTurnBook::new();
    let (seen, observed) = mpsc::channel();
    let ai = ObservingAi {
        turns: turns.clone(),
        reply: "  기다린 판단은 원칙과 맞습니다.  ",
        seen,
    };
    let narrator = AiJournalNarrator::new(&ai, Some(&turns), at(22, 0));
    let one = day(vec![note(1, at(9, 12), "신호를 기다렸다.")]);
    let review = tauri::async_runtime::block_on(narrator.narrate(&one)).expect("리뷰");
    assert_eq!(review.as_str(), "기다린 판단은 원칙과 맞습니다.");
    let _again = tauri::async_runtime::block_on(narrator.narrate(&one)).expect("다시 리뷰");
    let runs: Vec<_> = observed.try_iter().collect();
    assert_eq!(runs.len(), 2);
    for (purpose, kind, registered, id) in &runs {
        assert_eq!(
            (*purpose, *kind, *registered),
            (RunPurpose::JournalReview, RunKind::Analysis, true)
        );
        let prefix = format!("journal-review-{}-", at(22, 0).utc_seconds().as_i64());
        assert!(id.as_str().starts_with(&prefix), "{id:?}");
        assert!(turns.journal_review_of(id).is_none());
        assert!(turns.turn_of(id).is_none());
    }
    assert_ne!(
        runs.first().map(|run| run.3.clone()),
        runs.get(1).map(|run| run.3.clone()),
        "같은 시각에 두 번 돌아도 실행 id 가 겹치지 않는다"
    );
}

#[test]
fn overlong_reply_is_clipped_and_blank_reply_is_rejected() {
    let turns = ChatTurnBook::new();
    let (seen, _observed) = mpsc::channel();
    let long: &'static str = Box::leak("나".repeat(4_500).into_boxed_str());
    let ai = ObservingAi {
        turns: turns.clone(),
        reply: long,
        seen: seen.clone(),
    };
    let narrator = AiJournalNarrator::new(&ai, Some(&turns), at(22, 0));
    let one = day(vec![note(1, at(9, 12), "글")]);
    let review = tauri::async_runtime::block_on(narrator.narrate(&one)).expect("리뷰");
    assert_eq!(review.as_str().chars().count(), 4_000);
    let blank = ObservingAi {
        turns: turns.clone(),
        reply: "   ",
        seen,
    };
    let quiet = AiJournalNarrator::new(&blank, None, at(22, 0));
    assert_eq!(
        tauri::async_runtime::block_on(quiet.narrate(&one)),
        Err(AnalysisFailure::Rejected)
    );
}

fn journal_snapshot(schedule: scheduler::ScheduleRule) -> scheduler::JobStatusSnapshot {
    scheduler::JobStatusSnapshot {
        id: scheduler::ScheduledJobId::JournalReview,
        config: scheduler::JobConfig {
            kind: scheduler::JobKind::AiBackground,
            schedule,
            missed_policy: scheduler::MissedPolicy::CatchUpOnce,
            enabled: scheduler::JobEnablement::Enabled,
        },
        next_due: None,
        last_evaluated_at: None,
        last_succeeded_at: None,
        last_outcome: None,
        recent_history: Vec::new(),
    }
}

#[test]
fn review_cutoff_follows_the_time_set_in_settings_or_falls_back_to_ten_pm() {
    let one_am = scheduler::KstTimeOfDay::try_new(1, 30).expect("시각");
    assert_eq!(
        review_time(&[journal_snapshot(scheduler::ScheduleRule::DailyKst(one_am))]),
        (1, 30)
    );
    assert_eq!(review_time(&[]), (22, 0));
    assert_eq!(
        review_time(&[journal_snapshot(scheduler::ScheduleRule::EventTriggered)]),
        (22, 0)
    );
    let ten_pm = review_cutoff((22, 0)).expect("기준");
    let afternoon = review_cutoff((13, 30)).expect("기준");
    let day = domain::journal_review_days(at(15, 0), ten_pm).expect("날");
    assert_eq!(day.len(), 1);
    assert_eq!(
        domain::journal_review_days(at(15, 0), afternoon)
            .expect("날")
            .len(),
        2
    );
    review_cutoff((24, 0)).expect_err("범위 밖 시각");
}

#[test]
fn any_saved_review_refreshes_the_panel_and_copy_even_when_a_later_day_fails() {
    let saved = domain::JournalReview {
        id: domain::JournalReviewId::new(7),
        entry: JournalEntryId::new(1),
        text: JournalText::try_new("어제 글 리뷰").expect("글"),
        written_at: at(22, 0),
    };
    let interrupted = application::DailyJournalReviewError::Narration(AnalysisFailure::Interrupted);
    let failed_job = Err(scheduler::JobError::ExecutionFailed(String::from(
        "journal_ai:Interrupted",
    )));
    assert_eq!(
        settle_review(Err(application::DailyJournalReviewFailure {
            saved: vec![saved.clone()],
            error: interrupted,
        })),
        (ReviewAnnouncement::Announce, failed_job.clone())
    );
    assert_eq!(
        settle_review(Err(interrupted.into())),
        (ReviewAnnouncement::Quiet, failed_job)
    );
    assert_eq!(
        settle_review(Ok(application::DailyJournalReview::Reviewed(vec![
            saved.clone(),
            saved
        ]))),
        (
            ReviewAnnouncement::Announce,
            Ok(scheduler::JournalReviewJobOutcome::Reviewed(2))
        )
    );
    assert_eq!(
        settle_review(Ok(application::DailyJournalReview::NoEntries)),
        (
            ReviewAnnouncement::Quiet,
            Ok(scheduler::JournalReviewJobOutcome::NoEntries)
        )
    );
    assert_eq!(
        settle_review(Ok(application::DailyJournalReview::AlreadyReviewed)),
        (
            ReviewAnnouncement::Quiet,
            Ok(scheduler::JournalReviewJobOutcome::AlreadyReviewed)
        )
    );
}
