use super::{ChildWaitOutcome, wait_child_bounded, wait_child_bounded_with};
use crate::group_sweep::{DeadlineState, GroupTarget, LeaderStatus, WallDeadline};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

fn spawn_sleep() -> Child {
    Command::new("/bin/sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0_i32)
        .spawn()
        .expect("spawn sleep")
}

#[test]
fn the_wall_deadline_runs_on_its_own_timer_and_fires() {
    let mut deadline = WallDeadline::start(30_u64);
    let timer = match &deadline {
        WallDeadline::Timer { .. } => DeadlineState::Reached,
        WallDeadline::Steps { .. } => DeadlineState::Pending,
    };
    assert_eq!(
        timer,
        DeadlineState::Reached,
        "a timer thread keeps the bound"
    );
    let mut state = deadline.wait_step(50_u64);
    for _attempt in 0_u32..1_000_u32 {
        if state == DeadlineState::Reached {
            break;
        }
        state = deadline.wait_step(50_u64);
    }
    assert_eq!(state, DeadlineState::Reached);
}

#[test]
fn a_far_deadline_is_still_pending_after_one_step() {
    let mut deadline = WallDeadline::start(600_000_u64);
    assert_eq!(deadline.wait_step(50_u64), DeadlineState::Pending);
}

#[test]
fn a_hung_probe_child_times_out_and_is_reaped() {
    let mut child = spawn_sleep();
    let group = GroupTarget::for_spawned_child(child.id()).ok();

    let outcome = wait_child_bounded(&mut child, group, 100_u64);

    assert_eq!(outcome, ChildWaitOutcome::TimedOut);
    assert!(child.try_wait().expect("status").is_some(), "child reaped");
}

#[test]
fn a_slow_leader_check_does_not_stretch_the_wait_bound() {
    let mut child = spawn_sleep();
    let group = GroupTarget::for_spawned_child(child.id()).ok();
    let (_keep, stall) = mpsc::channel::<()>();
    let mut checks = 0_u32;

    let outcome = wait_child_bounded_with(&mut child, group, 200_u64, |_pid| {
        checks = checks.saturating_add(1_u32);
        match stall.recv_timeout(Duration::from_millis(400_u64)) {
            Ok(()) | Err(_) => {}
        }
        LeaderStatus::Live
    });

    assert_eq!(outcome, ChildWaitOutcome::TimedOut);
    assert!(
        checks <= 2_u32,
        "the bound is wall time, not a count of steps: {checks} checks"
    );
    assert!(child.try_wait().expect("status").is_some(), "child reaped");
}
