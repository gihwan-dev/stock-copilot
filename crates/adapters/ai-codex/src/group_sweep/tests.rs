use super::{
    GroupProbe, GroupRefusal, GroupSignals, GroupTarget, LeaderStatus, Membership,
    OwnedLeaderSignals, ProcessSignal, SweepOutcome, leader_status, leader_status_in,
    listed_members_in, live_members_in, membership_in, own_group, probe_group, sweep_group,
};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Signal(u32, ProcessSignal),
    Probe(GroupProbe),
    Pause,
}

fn target(pgid: u32) -> GroupTarget {
    GroupTarget::check(pgid, 1_000_000_u32, None).expect("valid test group")
}

struct ScriptedSignals {
    probes: VecDeque<GroupProbe>,
    events: Vec<Event>,
}

impl ScriptedSignals {
    fn new(probes: &[GroupProbe]) -> Self {
        Self {
            probes: probes.iter().copied().collect(),
            events: Vec::new(),
        }
    }
}

impl GroupSignals for ScriptedSignals {
    fn signal(&mut self, group: GroupTarget, signal: ProcessSignal) {
        self.events.push(Event::Signal(group.id(), signal));
    }

    fn probe(&mut self, _group: GroupTarget) -> GroupProbe {
        let probe = match self.probes.pop_front() {
            Some(next) => next,
            None => GroupProbe::Occupied,
        };
        self.events.push(Event::Probe(probe));
        probe
    }

    fn pause(&mut self) {
        self.events.push(Event::Pause);
    }
}

#[test]
fn sweep_probes_first_then_kills_and_stops_once_group_is_vacant() {
    let mut signals = ScriptedSignals::new(&[
        GroupProbe::Occupied,
        GroupProbe::Unknown,
        GroupProbe::Vacant,
    ]);
    let outcome = sweep_group(&mut signals, target(4242_u32), 10_u32);
    assert_eq!(outcome, SweepOutcome::Vacant);
    assert_eq!(
        signals.events,
        vec![
            Event::Probe(GroupProbe::Occupied),
            Event::Signal(4242_u32, ProcessSignal::Kill),
            Event::Pause,
            Event::Probe(GroupProbe::Unknown),
            Event::Signal(4242_u32, ProcessSignal::Kill),
            Event::Pause,
            Event::Probe(GroupProbe::Vacant),
        ]
    );
}

#[test]
fn sweep_of_an_already_vacant_group_sends_nothing() {
    let mut signals = ScriptedSignals::new(&[GroupProbe::Vacant]);
    let outcome = sweep_group(&mut signals, target(77_u32), 10_u32);
    assert_eq!(outcome, SweepOutcome::Vacant);
    assert_eq!(signals.events, vec![Event::Probe(GroupProbe::Vacant)]);
}

#[test]
fn sweep_gives_up_after_budget_when_group_never_empties() {
    let mut signals = ScriptedSignals::new(&[]);
    let outcome = sweep_group(&mut signals, target(7_u32), 3_u32);
    assert_eq!(outcome, SweepOutcome::BudgetSpent);
    assert_eq!(
        signals.events,
        vec![
            Event::Probe(GroupProbe::Occupied),
            Event::Signal(7_u32, ProcessSignal::Kill),
            Event::Pause,
            Event::Probe(GroupProbe::Occupied),
            Event::Signal(7_u32, ProcessSignal::Kill),
            Event::Pause,
            Event::Probe(GroupProbe::Occupied),
            Event::Signal(7_u32, ProcessSignal::Kill),
            Event::Pause,
        ]
    );
}

#[test]
fn sweep_with_zero_budget_sends_nothing() {
    let mut signals = ScriptedSignals::new(&[]);
    let outcome = sweep_group(&mut signals, target(13_u32), 0_u32);
    assert_eq!(outcome, SweepOutcome::BudgetSpent);
    assert_eq!(signals.events, Vec::new());
}

#[test]
fn group_target_refuses_every_group_that_is_not_a_child_group() {
    let own_pid = 500_u32;
    let own = Some(400_u32);
    assert_eq!(
        GroupTarget::check(0_u32, own_pid, own),
        Err(GroupRefusal::Unset)
    );
    assert_eq!(
        GroupTarget::check(1_u32, own_pid, own),
        Err(GroupRefusal::Init)
    );
    assert_eq!(
        GroupTarget::check(2_147_483_648_u32, own_pid, own),
        Err(GroupRefusal::OutOfRange)
    );
    assert_eq!(
        GroupTarget::check(u32::MAX, own_pid, own),
        Err(GroupRefusal::OutOfRange)
    );
    assert_eq!(
        GroupTarget::check(500_u32, own_pid, own),
        Err(GroupRefusal::OwnProcess)
    );
    assert_eq!(
        GroupTarget::check(400_u32, own_pid, own),
        Err(GroupRefusal::OwnGroup)
    );
    assert_eq!(
        GroupTarget::check(2_147_483_647_u32, own_pid, own).map(GroupTarget::id),
        Ok(2_147_483_647_u32)
    );
    assert_eq!(
        GroupTarget::check(4242_u32, own_pid, own).map(GroupTarget::id),
        Ok(4242_u32)
    );
    assert_eq!(
        GroupTarget::check(400_u32, own_pid, None).map(GroupTarget::id),
        Ok(400_u32)
    );
}

#[test]
fn group_target_refuses_this_process_and_its_own_group() {
    let own_pid = std::process::id();
    assert_eq!(
        GroupTarget::for_spawned_child(0_u32),
        Err(GroupRefusal::Unset)
    );
    assert_eq!(
        GroupTarget::for_spawned_child(1_u32),
        Err(GroupRefusal::Init)
    );
    assert_eq!(
        GroupTarget::for_spawned_child(own_pid),
        Err(GroupRefusal::OwnProcess)
    );
    if let Some(group) = own_group() {
        let expected = if group == own_pid {
            GroupRefusal::OwnProcess
        } else {
            GroupRefusal::OwnGroup
        };
        assert_eq!(GroupTarget::for_spawned_child(group), Err(expected));
    }
    let mut child = spawn_sleep();
    let pgid = child.id();
    assert_eq!(
        GroupTarget::for_spawned_child(pgid).map(GroupTarget::id),
        Ok(pgid)
    );
    child.kill().expect("kill sleep");
    let _status = child.wait().expect("reap sleep");
}

#[test]
fn live_members_ignore_zombies_other_groups_and_broken_lines() {
    let group = target(4242_u32);
    assert_eq!(
        live_members_in("  4242 Ss\n 4242 Z\n   99 R\n", group),
        GroupProbe::Occupied
    );
    assert_eq!(
        live_members_in(" 4242 Z+\n   99 S\n 42420 S\n  424 S\n", group),
        GroupProbe::Vacant
    );
    assert_eq!(live_members_in("4242\n\n", group), GroupProbe::Vacant);
    assert_eq!(live_members_in("", group), GroupProbe::Vacant);
}

#[test]
fn pgrep_listing_marks_listed_pids_and_any_member() {
    assert_eq!(membership_in("41190\n4242\n", 4242_u32), Membership::Listed);
    assert_eq!(membership_in("42420\n424\n", 4242_u32), Membership::Absent);
    assert_eq!(membership_in("", 4242_u32), Membership::Absent);
    assert_eq!(listed_members_in("41190\n"), GroupProbe::Occupied);
    assert_eq!(listed_members_in("\n  \n"), GroupProbe::Vacant);
    assert_eq!(listed_members_in(""), GroupProbe::Vacant);
}

#[test]
fn leader_status_reads_zombie_rows_as_exited_and_missing_rows_as_unknown() {
    assert_eq!(leader_status_in("Z\n"), LeaderStatus::Exited);
    assert_eq!(leader_status_in("Z+\n"), LeaderStatus::Exited);
    assert_eq!(leader_status_in("S+\n"), LeaderStatus::Live);
    assert_eq!(leader_status_in("R\n"), LeaderStatus::Live);
    assert_eq!(leader_status_in(""), LeaderStatus::Unknown);
    assert_eq!(leader_status_in("  \n"), LeaderStatus::Unknown);
}

fn spawn_group_with_background_member() -> (Child, BufReader<std::process::ChildStdout>) {
    let mut child = Command::new("/bin/sh")
        .args(["-c", "sleep 30 & echo $!; wait"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0_i32)
        .spawn()
        .expect("spawn group");
    let stdout = child.stdout.take().expect("stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let _read = reader.read_line(&mut line).expect("member pid line");
    let _member: u32 = line.trim().parse().expect("member pid");
    (child, reader)
}

fn drain(mut stdout: BufReader<std::process::ChildStdout>) {
    let mut rest = Vec::new();
    let _bytes = stdout.read_to_end(&mut rest).expect("stdout reaches eof");
}

#[test]
fn real_sweep_kills_a_member_that_outlived_its_killed_but_unreaped_leader() {
    let (mut child, stdout) = spawn_group_with_background_member();
    let group = target(child.id());
    child.kill().expect("kill leader only");
    assert_eq!(probe_group(group), GroupProbe::Occupied);

    let outcome = sweep_group(&mut OwnedLeaderSignals::new(), group, 100_u32);

    assert_eq!(outcome, SweepOutcome::Vacant);
    assert_eq!(probe_group(group), GroupProbe::Vacant);
    let _status = child.wait().expect("reap leader after sweep");
    drain(stdout);
}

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
fn leader_status_tells_a_live_child_from_an_exited_unreaped_one() {
    let mut child = spawn_sleep();
    assert_eq!(leader_status(child.id()), LeaderStatus::Live);
    child.kill().expect("kill sleep");
    let (_keep, wait) = std::sync::mpsc::channel::<()>();
    let mut status = leader_status(child.id());
    for _attempt in 0_u32..1_000_u32 {
        if status == LeaderStatus::Exited {
            break;
        }
        match wait.recv_timeout(std::time::Duration::from_millis(10_u64)) {
            Ok(()) | Err(_) => {}
        }
        status = leader_status(child.id());
    }
    assert_eq!(status, LeaderStatus::Exited);
    let _status = child.wait().expect("reap sleep");
}
