use super::{ChildWaitOutcome, DeadlineState, ProbeDeadline, wait_child_bounded};
use crate::group_sweep::GroupTarget;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

#[test]
fn the_probe_deadline_runs_on_its_own_timer_and_fires() {
    let mut deadline = ProbeDeadline::start(30_u64);
    let timer = match &deadline {
        ProbeDeadline::Timer { .. } => DeadlineState::Reached,
        ProbeDeadline::Steps { .. } => DeadlineState::Pending,
    };
    assert_eq!(
        timer,
        DeadlineState::Reached,
        "a timer thread keeps the bound"
    );
    let mut state = deadline.wait_step();
    for _attempt in 0_u32..1_000_u32 {
        if state == DeadlineState::Reached {
            break;
        }
        state = deadline.wait_step();
    }
    assert_eq!(state, DeadlineState::Reached);
}

#[test]
fn a_far_deadline_is_still_pending_after_one_step() {
    let mut deadline = ProbeDeadline::start(600_000_u64);
    assert_eq!(deadline.wait_step(), DeadlineState::Pending);
}

#[test]
fn a_hung_probe_child_times_out_and_is_reaped() {
    let mut child = Command::new("/bin/sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0_i32)
        .spawn()
        .expect("spawn sleep");
    let group = GroupTarget::for_spawned_child(child.id()).ok();

    let outcome = wait_child_bounded(&mut child, group, 100_u64);

    assert_eq!(outcome, ChildWaitOutcome::TimedOut);
    assert!(child.try_wait().expect("status").is_some(), "child reaped");
}
