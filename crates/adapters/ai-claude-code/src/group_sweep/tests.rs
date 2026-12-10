use super::{
    GroupProbe, GroupRefusal, GroupSignals, GroupTarget, LeaderStatus, Membership,
    OwnedLeaderSignals, SweepOutcome, leader_status, leader_status_in, listed_members_in,
    live_members_in, membership_in, own_group, probe_group, sweep_group,
};
use crate::discovery::force_kill_probe_group_with;
use crate::process::{ChildLiveness, ProcessSignal, SharedChild};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;

const GATE_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    CancelReturned,
    GateTimedOut,
    Signal(u32, ProcessSignal),
    Dropped(ProcessSignal),
    Probe(GroupProbe),
    LeaderAtProbe(ChildLiveness),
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
    assert_eq!(GroupTarget::try_new(0_u32), Err(GroupRefusal::Unset));
    assert_eq!(GroupTarget::try_new(1_u32), Err(GroupRefusal::Init));
    assert_eq!(GroupTarget::try_new(own_pid), Err(GroupRefusal::OwnProcess));
    if let Some(group) = own_group() {
        let expected = if group == own_pid {
            GroupRefusal::OwnProcess
        } else {
            GroupRefusal::OwnGroup
        };
        assert_eq!(GroupTarget::try_new(group), Err(expected));
    }
    let mut child = spawn_sleep();
    let pgid = child.id();
    assert_eq!(GroupTarget::try_new(pgid).map(GroupTarget::id), Ok(pgid));
    assert_eq!(
        GroupTarget::for_spawned_child(pgid).map(GroupTarget::id),
        Ok(pgid)
    );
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

struct DroppingSignals {
    inner: OwnedLeaderSignals,
    to_drop: VecDeque<ProcessSignal>,
    events: Vec<Event>,
}

impl DroppingSignals {
    fn new(to_drop: &[ProcessSignal]) -> Self {
        Self {
            inner: OwnedLeaderSignals::new(),
            to_drop: to_drop.iter().copied().collect(),
            events: Vec::new(),
        }
    }

    fn probes(&self) -> Vec<GroupProbe> {
        self.events
            .iter()
            .filter_map(|event| match event {
                Event::Probe(probe) => Some(*probe),
                Event::CancelReturned
                | Event::GateTimedOut
                | Event::Signal(..)
                | Event::Dropped(_)
                | Event::LeaderAtProbe(_)
                | Event::Pause => None,
            })
            .collect()
    }
}

impl GroupSignals for DroppingSignals {
    fn signal(&mut self, group: GroupTarget, signal: ProcessSignal) {
        if self.to_drop.front() == Some(&signal) {
            let _dropped = self.to_drop.pop_front();
            self.events.push(Event::Dropped(signal));
            return;
        }
        self.events.push(Event::Signal(group.id(), signal));
        self.inner.signal(group, signal);
    }

    fn probe(&mut self, group: GroupTarget) -> GroupProbe {
        let probe = self.inner.probe(group);
        self.events.push(Event::Probe(probe));
        probe
    }

    fn pause(&mut self) {
        self.events.push(Event::Pause);
        self.inner.pause();
    }
}

#[test]
fn blocking_termination_sweeps_a_member_that_missed_the_first_group_kill() {
    let (child, stdout) = spawn_group_with_background_member();
    let shared = SharedChild::new(child);
    let mut signals = DroppingSignals::new(&[ProcessSignal::Kill]);

    let status = shared.terminate_blocking(&mut signals);

    assert!(status.is_some());
    assert_eq!(
        signals.events.first(),
        Some(&Event::Dropped(ProcessSignal::Kill))
    );
    let probes = signals.probes();
    assert_eq!(probes.first(), Some(&GroupProbe::Occupied));
    assert_eq!(probes.last(), Some(&GroupProbe::Vacant));
    assert_eq!(shared.check_liveness(), ChildLiveness::Exited);
    drain(stdout);
}

#[test]
fn probe_force_kill_sweeps_a_member_that_missed_the_first_group_signals() {
    let (mut child, stdout) = spawn_group_with_background_member();
    let group = GroupTarget::try_new(child.id()).ok();
    let mut signals = DroppingSignals::new(&[ProcessSignal::Terminate, ProcessSignal::Kill]);

    force_kill_probe_group_with(&mut signals, &mut child, group);

    assert_eq!(
        signals.events.get(..2_usize),
        Some(
            &[
                Event::Dropped(ProcessSignal::Terminate),
                Event::Dropped(ProcessSignal::Kill)
            ][..]
        )
    );
    let probes = signals.probes();
    assert_eq!(probes.first(), Some(&GroupProbe::Occupied));
    assert_eq!(probes.last(), Some(&GroupProbe::Vacant));
    drain(stdout);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateState {
    Closed,
    Open,
}

struct GatedSignals {
    log: mpsc::Sender<Event>,
    gate: mpsc::Receiver<()>,
    child: Arc<SharedChild>,
    opened: GateState,
}

impl GatedSignals {
    fn record(&self, event: Event) {
        match self.log.send(event) {
            Ok(()) | Err(_) => {}
        }
    }

    fn pass_gate(&mut self) {
        if self.opened == GateState::Closed {
            match self.gate.recv_timeout(GATE_LIMIT) {
                Ok(()) => {}
                Err(_) => self.record(Event::GateTimedOut),
            }
            self.opened = GateState::Open;
        }
    }
}

impl GroupSignals for GatedSignals {
    fn signal(&mut self, group: GroupTarget, signal: ProcessSignal) {
        self.pass_gate();
        self.record(Event::Signal(group.id(), signal));
        signal_for_test(group, signal);
    }

    fn probe(&mut self, group: GroupTarget) -> GroupProbe {
        self.pass_gate();
        self.record(Event::LeaderAtProbe(self.child.check_liveness()));
        let probe = probe_group(group);
        self.record(Event::Probe(probe));
        probe
    }

    fn pause(&mut self) {
        self.record(Event::Pause);
        OwnedLeaderSignals::new().pause();
    }
}

fn signal_for_test(group: GroupTarget, signal: ProcessSignal) {
    OwnedLeaderSignals::new().signal(group, signal);
}

struct RecordingSignals {
    log: mpsc::Sender<Event>,
}

impl GroupSignals for RecordingSignals {
    fn signal(&mut self, group: GroupTarget, signal: ProcessSignal) {
        match self.log.send(Event::Signal(group.id(), signal)) {
            Ok(()) | Err(_) => {}
        }
    }

    fn probe(&mut self, _group: GroupTarget) -> GroupProbe {
        match self.log.send(Event::Probe(GroupProbe::Vacant)) {
            Ok(()) | Err(_) => {}
        }
        GroupProbe::Vacant
    }

    fn pause(&mut self) {
        match self.log.send(Event::Pause) {
            Ok(()) | Err(_) => {}
        }
    }
}

fn collect(log: &mpsc::Receiver<Event>) -> Vec<Event> {
    let mut events = Vec::new();
    while let Ok(event) = log.recv_timeout(GATE_LIMIT) {
        events.push(event);
    }
    events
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
fn cancel_returns_before_the_first_group_kill_and_the_sweep_which_run_before_the_reap() {
    let child = spawn_sleep();
    let pgid = child.id();
    let shared = SharedChild::new(child);
    let (log_tx, log_rx) = mpsc::channel::<Event>();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let signals = GatedSignals {
        log: log_tx.clone(),
        gate: gate_rx,
        child: Arc::clone(&shared),
        opened: GateState::Closed,
    };
    let (second_tx, second_rx) = mpsc::channel::<Event>();

    shared.cancel_and_kill_with(signals);
    log_tx.send(Event::CancelReturned).expect("log");
    shared.cancel_and_kill_with(RecordingSignals { log: second_tx });
    gate_tx.send(()).expect("open gate");
    {
        let _closed = log_tx;
    }
    let events = collect(&log_rx);

    assert!(shared.is_cancelled());
    assert_eq!(collect(&second_rx), Vec::new());
    assert!(!events.contains(&Event::GateTimedOut));
    assert_eq!(
        events.get(..3_usize),
        Some(
            &[
                Event::CancelReturned,
                Event::Signal(pgid, ProcessSignal::Kill),
                Event::LeaderAtProbe(ChildLiveness::Alive),
            ][..]
        )
    );
    assert_eq!(events.last(), Some(&Event::Probe(GroupProbe::Vacant)));
    assert!(
        events.iter().all(|event| targets_only(*event, pgid)),
        "every signal must target the child's own group"
    );
    assert_eq!(wait_until_exited(&shared), ChildLiveness::Exited);
}

fn targets_only(event: Event, pgid: u32) -> bool {
    match event {
        Event::Signal(target, _) => target == pgid,
        Event::CancelReturned
        | Event::GateTimedOut
        | Event::Dropped(_)
        | Event::Probe(_)
        | Event::LeaderAtProbe(_)
        | Event::Pause => true,
    }
}

#[test]
fn cancel_after_reap_sends_no_signal_at_all() {
    let child = Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0_i32)
        .spawn()
        .expect("spawn sh");
    let shared = SharedChild::new(child);
    let _reaped = shared.kill_and_reap_blocking();
    let (log_tx, log_rx) = mpsc::channel::<Event>();

    shared.cancel_and_kill_with(RecordingSignals { log: log_tx });
    let mut again = RecordingSignals {
        log: mpsc::channel::<Event>().0,
    };
    let second = shared.terminate_blocking(&mut again);

    assert!(shared.is_cancelled());
    assert!(second.is_some());
    assert_eq!(collect(&log_rx), Vec::new());
}

#[test]
fn real_cancel_clears_the_whole_group() {
    let (child, stdout) = spawn_group_with_background_member();
    let shared = SharedChild::new(child);

    shared.cancel_and_kill_nonblocking();

    drain(stdout);
    assert_eq!(wait_until_exited(&shared), ChildLiveness::Exited);
}

fn wait_until_exited(shared: &SharedChild) -> ChildLiveness {
    let (_keep, wait) = mpsc::channel::<()>();
    let mut last = shared.check_liveness();
    for _attempt in 0_u32..1_000_u32 {
        if last == ChildLiveness::Exited {
            break;
        }
        match wait.recv_timeout(Duration::from_millis(10_u64)) {
            Ok(()) | Err(_) => {}
        }
        last = shared.check_liveness();
    }
    last
}

#[test]
fn leader_status_tells_a_live_child_from_an_exited_unreaped_one() {
    let mut child = spawn_sleep();
    assert_eq!(leader_status(child.id()), LeaderStatus::Live);
    child.kill().expect("kill sleep");
    let (_keep, wait) = mpsc::channel::<()>();
    let mut status = leader_status(child.id());
    for _attempt in 0_u32..1_000_u32 {
        if status == LeaderStatus::Exited {
            break;
        }
        match wait.recv_timeout(Duration::from_millis(10_u64)) {
            Ok(()) | Err(_) => {}
        }
        status = leader_status(child.id());
    }
    assert_eq!(status, LeaderStatus::Exited);
    let _status = child.wait().expect("reap sleep");
}

#[test]
fn kill_reap_then_runs_the_cleanup_only_after_the_whole_group_is_gone() {
    let (child, stdout) = spawn_group_with_background_member();
    let group = target(child.id());
    let shared = SharedChild::new(child);
    let observed = Arc::clone(&shared);
    let (done_tx, done_rx) = mpsc::channel::<(ChildLiveness, GroupProbe)>();

    shared.kill_reap_then(move || {
        match done_tx.send((observed.check_liveness(), probe_group(group))) {
            Ok(()) | Err(_) => {}
        }
    });

    assert_eq!(
        done_rx.recv_timeout(GATE_LIMIT),
        Ok((ChildLiveness::Exited, GroupProbe::Vacant))
    );
    assert!(shared.is_cancelled());
    drain(stdout);
}
