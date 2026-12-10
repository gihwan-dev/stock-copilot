use super::{
    GroupProbe, GroupSignals, LeaderState, SweepOutcome, probe_leader, probe_process_group,
    sweep_group, sweep_reaped_group,
};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Kill(u32),
    Leader(LeaderState),
    Probe(GroupProbe),
    Pause,
}

struct ScriptedSignals {
    leader: VecDeque<LeaderState>,
    probes: VecDeque<GroupProbe>,
    events: Vec<Event>,
}

impl ScriptedSignals {
    fn new(leader: &[LeaderState], probes: &[GroupProbe]) -> Self {
        Self {
            leader: leader.iter().copied().collect(),
            probes: probes.iter().copied().collect(),
            events: Vec::new(),
        }
    }

    fn count(&self, wanted: Event) -> usize {
        self.events.iter().filter(|event| **event == wanted).count()
    }
}

impl GroupSignals for ScriptedSignals {
    fn kill_group(&mut self, pgid: u32) {
        self.events.push(Event::Kill(pgid));
    }

    fn leader_state(&mut self) -> LeaderState {
        let state = match self.leader.pop_front() {
            Some(next) => next,
            None => LeaderState::Exited,
        };
        self.events.push(Event::Leader(state));
        state
    }

    fn probe_group(&mut self, _pgid: u32) -> GroupProbe {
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
fn sweep_kills_again_after_leader_exits_and_stops_once_group_is_vacant() {
    let mut signals = ScriptedSignals::new(
        &[
            LeaderState::Running,
            LeaderState::Exited,
            LeaderState::Exited,
        ],
        &[GroupProbe::Occupied, GroupProbe::Vacant],
    );
    let outcome = sweep_group(&mut signals, 4242_u32, 10_u32);
    assert_eq!(outcome, SweepOutcome::Vacant);
    assert_eq!(
        signals.events,
        vec![
            Event::Kill(4242_u32),
            Event::Leader(LeaderState::Running),
            Event::Pause,
            Event::Kill(4242_u32),
            Event::Leader(LeaderState::Exited),
            Event::Kill(4242_u32),
            Event::Probe(GroupProbe::Occupied),
            Event::Pause,
            Event::Kill(4242_u32),
            Event::Leader(LeaderState::Exited),
            Event::Kill(4242_u32),
            Event::Probe(GroupProbe::Vacant),
        ]
    );
}

#[test]
fn sweep_gives_up_after_budget_when_group_never_empties() {
    let mut signals = ScriptedSignals::new(&[], &[]);
    let outcome = sweep_group(&mut signals, 7_u32, 3_u32);
    assert_eq!(outcome, SweepOutcome::BudgetSpent);
    assert_eq!(signals.count(Event::Kill(7_u32)), 6_usize);
    assert_eq!(signals.count(Event::Probe(GroupProbe::Occupied)), 3_usize);
    assert_eq!(signals.count(Event::Pause), 3_usize);
}

#[test]
fn sweep_with_leader_that_never_exits_is_bounded_and_never_probes() {
    let mut signals = ScriptedSignals::new(&[LeaderState::Running; 8], &[]);
    let outcome = sweep_group(&mut signals, 9_u32, 4_u32);
    assert_eq!(outcome, SweepOutcome::BudgetSpent);
    assert_eq!(signals.count(Event::Kill(9_u32)), 4_usize);
    assert_eq!(signals.count(Event::Pause), 4_usize);
    assert_eq!(signals.count(Event::Probe(GroupProbe::Vacant)), 0_usize);
    assert_eq!(signals.count(Event::Probe(GroupProbe::Occupied)), 0_usize);
}

#[test]
fn sweep_keeps_going_when_probe_cannot_run() {
    let mut signals = ScriptedSignals::new(&[], &[GroupProbe::Unknown, GroupProbe::Vacant]);
    let outcome = sweep_group(&mut signals, 11_u32, 5_u32);
    assert_eq!(outcome, SweepOutcome::Vacant);
    assert_eq!(signals.count(Event::Probe(GroupProbe::Unknown)), 1_usize);
    assert_eq!(signals.count(Event::Probe(GroupProbe::Vacant)), 1_usize);
    assert_eq!(signals.count(Event::Kill(11_u32)), 4_usize);
}

#[test]
fn sweep_with_zero_budget_sends_nothing() {
    let mut signals = ScriptedSignals::new(&[], &[]);
    let outcome = sweep_group(&mut signals, 13_u32, 0_u32);
    assert_eq!(outcome, SweepOutcome::BudgetSpent);
    assert_eq!(signals.events, Vec::new());
}

#[test]
fn probes_never_target_the_callers_own_group() {
    assert_eq!(probe_process_group(0_u32), GroupProbe::Vacant);
    assert_eq!(probe_leader(0_u32), LeaderState::Exited);
}

fn spawn_group_with_background_member() -> (Child, u32) {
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
    let member: u32 = line.trim().parse().expect("member pid");
    child.stdout = Some(reader.into_inner());
    (child, member)
}

#[test]
fn leader_probe_tells_a_live_leader_from_a_reaped_one() {
    let mut child = Command::new("/bin/sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0_i32)
        .spawn()
        .expect("spawn sleep");
    let pid = child.id();
    assert_eq!(probe_leader(pid), LeaderState::Running);
    child.kill().expect("kill");
    let _status = child.wait().expect("reap");
    assert_eq!(probe_leader(pid), LeaderState::Exited);
}

#[test]
fn real_sweep_kills_a_member_that_outlived_its_leader() {
    let (mut child, member) = spawn_group_with_background_member();
    let pgid = child.id();
    let mut stdout = child.stdout.take().expect("stdout");
    child.kill().expect("kill leader only");
    let _status = child.wait().expect("reap leader");
    assert_eq!(probe_leader(member), LeaderState::Running);
    assert_eq!(probe_process_group(pgid), GroupProbe::Occupied);

    assert_eq!(sweep_reaped_group(pgid), SweepOutcome::Vacant);

    assert_eq!(probe_process_group(pgid), GroupProbe::Vacant);
    let mut rest = Vec::new();
    let _bytes = stdout.read_to_end(&mut rest).expect("stdout reaches eof");
}
