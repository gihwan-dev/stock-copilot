use application::{SourceState, SourceStatus};
use domain::DataSource;

use super::{
    AiLimit, ClaudeInstall, GetSelfCheckRequest, UiAiRuntime, UiSelfCheckProblem, self_check_view,
    status_view,
};
use crate::toss_link::TossConnectionState;

fn at(seconds: i64) -> domain::Timestamp {
    domain::Timestamp::from_parts(
        domain::UnixSeconds::new(seconds),
        domain::Nanosecond::new(0),
        domain::OffsetSeconds::new(0),
    )
    .expect("시각")
}

#[test]
fn toss_problems_come_before_claude_and_only_one_shows() {
    assert_eq!(
        self_check_view(
            Some(TossConnectionState::IpNotAllowed),
            ClaudeInstall::Missing
        )
        .problem,
        UiSelfCheckProblem::IpNotAllowed
    );
    assert_eq!(
        self_check_view(
            Some(TossConnectionState::KeyInUse),
            ClaudeInstall::Installed
        )
        .problem,
        UiSelfCheckProblem::TossKeyShared
    );
    assert_eq!(
        self_check_view(
            Some(TossConnectionState::Forbidden),
            ClaudeInstall::Installed
        )
        .problem,
        UiSelfCheckProblem::TossKeyPermission
    );
    let missing = self_check_view(Some(TossConnectionState::Connected), ClaudeInstall::Missing);
    assert_eq!(missing.problem, UiSelfCheckProblem::ClaudeMissing);
    super::super::tests::assert_response_snapshot("get_self_check", &missing);
}

#[test]
fn healthy_or_unknown_state_shows_nothing() {
    for state in [
        None,
        Some(TossConnectionState::Connected),
        Some(TossConnectionState::NeedsKeys),
    ] {
        assert_eq!(
            self_check_view(state, ClaudeInstall::Installed).problem,
            UiSelfCheckProblem::None
        );
    }
}

#[test]
fn status_lists_sources_with_kst_success_time_and_ai_wait() {
    let success = at(1_795_566_600);
    let statuses = vec![
        SourceStatus::try_new(
            DataSource::Yonhap,
            SourceState::Healthy,
            Some(success),
            Some(success),
        )
        .expect("상태"),
        SourceStatus::initial(DataSource::KindDisclosure),
    ];
    let view = status_view(
        ClaudeInstall::Installed,
        AiLimit::Waiting(at(1_795_586_400)),
        &statuses,
    );
    assert_eq!(view.ai_runtime, UiAiRuntime::Ready);
    assert_eq!(
        view.ai_resumes_at.as_deref(),
        Some("2026-11-25T15:00:00+09:00")
    );
    let listed = view.sources.len();
    assert_eq!(listed, 2);
    super::super::tests::assert_response_snapshot("get_status", &view);
}

#[test]
fn request_refuses_unknown_fields() {
    let _ok: GetSelfCheckRequest = serde_json::from_str(r#"{"scope":"current"}"#).expect("요청");
    let _extra = serde_json::from_str::<GetSelfCheckRequest>(r#"{"scope":"current","x":1}"#)
        .expect_err("모르는 필드 거부");
}

#[test]
fn only_a_blocked_web_model_check_reaches_the_status_view() {
    use crate::ai_runtime::WebModelCheck;
    assert_eq!(
        super::web_model_view(WebModelCheck::Blocked),
        Some(super::UiWebModel::Blocked)
    );
    for retrying in [
        crate::ai_runtime::RetryWhen::Later,
        crate::ai_runtime::RetryWhen::NextRequest,
    ] {
        assert_eq!(
            super::web_model_view(WebModelCheck::Retrying(retrying)),
            Some(super::UiWebModel::Retrying)
        );
    }
    assert_eq!(
        super::web_model_view(WebModelCheck::NeedsKey),
        Some(super::UiWebModel::NeedsKey)
    );
    assert_eq!(
        serde_json::to_string(&super::UiWebModel::NeedsKey).expect("직렬화"),
        r#""needs-key""#
    );
    for quiet in [
        WebModelCheck::Unchecked,
        WebModelCheck::Checking,
        WebModelCheck::Verified,
    ] {
        assert_eq!(super::web_model_view(quiet), None, "{quiet:?}");
    }
    let quiet = status_view(ClaudeInstall::Installed, AiLimit::Available, &[]);
    assert!(
        !serde_json::to_string(&quiet)
            .expect("직렬화")
            .contains("web_model")
    );
    let blocked = super::UiStatusView {
        web_model: super::web_model_view(WebModelCheck::Blocked),
        ..quiet
    };
    assert!(
        serde_json::to_string(&blocked)
            .expect("직렬화")
            .contains(r#""web_model":"blocked""#)
    );
    let retrying = super::UiStatusView {
        web_model: Some(super::UiWebModel::Retrying),
        ..blocked
    };
    assert!(
        serde_json::to_string(&retrying)
            .expect("직렬화")
            .contains(r#""web_model":"retrying""#)
    );
}
