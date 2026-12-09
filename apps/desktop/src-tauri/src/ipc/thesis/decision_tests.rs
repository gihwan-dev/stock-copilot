use super::wire::{UiThesisDecisionAction, UiThesisDecisionRequest};
use super::{UiClaimStatus, UiThesisChange, to_thesis_view};
use crate::ipc::error::IpcErrorKind;
use domain::{
    ChangeReason, ClaimId, CriterionAssessment, CriterionKind, CriterionVerdict, Evidence,
    EvidenceRef, EvidenceUrl, KillCriterion, NormalizedUrl, ProposedChange, Thesis,
    ThesisOperation, ThesisPatch, UntrustedText,
};

fn text(value: &str) -> UntrustedText {
    UntrustedText::try_new(value).expect("문장")
}

fn propose(thesis: &mut Thesis, operation: ThesisOperation) {
    let url = NormalizedUrl::try_new("https://example.com/filing").expect("주소");
    let evidence = Evidence::try_new(vec![EvidenceRef::Web(
        EvidenceUrl::try_new(url).expect("웹 근거"),
    )])
    .expect("근거");
    let change = ProposedChange::new(
        operation,
        evidence,
        ChangeReason::try_new(text("검토 요청"), text("모델"), text("버전")).expect("이유"),
    );
    let patch = ThesisPatch::try_new(vec![change]).expect("변경");
    thesis.apply_batch(thesis.version(), patch).expect("적용");
}

#[test]
fn pending_criterion_and_judgment_can_be_decided_once_by_sequence() {
    let mut thesis = Thesis::new();
    let id = ClaimId::try_new("criterion").expect("식별자");
    let criterion = KillCriterion::new(
        id.clone(),
        CriterionKind::Narrative(text("계약이 해지된다")),
    )
    .expect("조건");
    propose(&mut thesis, ThesisOperation::AddKillCriterion(criterion));
    let pending = to_thesis_view(&thesis, &[]);
    assert_eq!(pending.claims[0].status, UiClaimStatus::NeedsReview);
    assert_eq!(pending.claims[0].pending_sequence.as_deref(), Some("1"));
    let confirm = UiThesisDecisionRequest {
        base_version: None,
        sequence: String::from("1"),
        action: UiThesisDecisionAction::Confirm,
    };
    assert_stale_rejected(&mut thesis);
    confirm.apply(&mut thesis).expect("조건 확인");
    assert_eq!(
        confirm.apply(&mut thesis).expect_err("이미 처리").kind,
        IpcErrorKind::UserFixable
    );
    propose(
        &mut thesis,
        ThesisOperation::JudgeCriterion(id, CriterionAssessment::Ai(CriterionVerdict::Met)),
    );
    let judgment = to_thesis_view(&thesis, &[]);
    assert_eq!(judgment.claims[0].text, "계약이 해지된다");
    assert_eq!(judgment.claims[0].pending_sequence.as_deref(), Some("3"));
    UiThesisDecisionRequest {
        base_version: None,
        sequence: String::from("3"),
        action: UiThesisDecisionAction::Reject,
    }
    .apply(&mut thesis)
    .expect("판정 제외");
    let decided = to_thesis_view(&thesis, &[]);
    assert_eq!(decided.claims.len(), 0);
    assert_eq!(decided.history[0].change, UiThesisChange::UserRejected);
    assert_eq!(
        decided.history[0].subject.as_deref(),
        Some("계약이 해지된다")
    );
    assert_eq!(decided.history[2].change, UiThesisChange::UserConfirmed);
    assert_eq!(
        decided.history[2].subject.as_deref(),
        Some("계약이 해지된다")
    );
    let invalid = UiThesisDecisionRequest {
        base_version: None,
        sequence: String::from("-1"),
        action: UiThesisDecisionAction::Confirm,
    };
    assert_eq!(
        invalid.apply(&mut thesis).expect_err("잘못된 번호").kind,
        IpcErrorKind::UserFixable
    );
}

fn assert_stale_rejected(thesis: &mut Thesis) {
    let stale = UiThesisDecisionRequest {
        base_version: Some(String::from("0")),
        sequence: String::from("1"),
        action: UiThesisDecisionAction::Confirm,
    };
    assert_eq!(
        stale.apply(thesis).expect_err("이전 버전").kind,
        IpcErrorKind::UserFixable
    );
}
