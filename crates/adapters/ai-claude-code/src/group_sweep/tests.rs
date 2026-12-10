use super::{
    GroupProbe, GroupSignals, LeaderState, SweepOutcome, probe_process_group, sweep_group,
    sweep_reaped_group,
};
use crate::process::SharedChild;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;

const GATE_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    CancelReturned,
    GateTimedOut,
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
fn probe_never_targets_the_callers_own_group() {
    assert_eq!(probe_process_group(0_u32), GroupProbe::Vacant);
}

fn spawn_group_with_background_member() -> (std::process::Child, u32) {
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

fn pid_is_present(pid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-s", "0", "--", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[test]
fn real_sweep_kills_a_member_that_outlived_its_leader() {
    let (mut child, member) = spawn_group_with_background_member();
    let pgid = child.id();
    let mut stdout = child.stdout.take().expect("stdout");
    child.kill().expect("kill leader only");
    let _status = child.wait().expect("reap leader");
    assert!(pid_is_present(member), "member must outlive its leader");
    assert_eq!(probe_process_group(pgid), GroupProbe::Occupied);

    assert_eq!(sweep_reaped_group(pgid), SweepOutcome::Vacant);

    assert_eq!(probe_process_group(pgid), GroupProbe::Vacant);
    let mut rest = Vec::new();
    let _bytes = stdout.read_to_end(&mut rest).expect("stdout reaches eof");
}

struct GatedSignals {
    log: mpsc::Sender<Event>,
    gate: mpsc::Receiver<()>,
    child: Arc<SharedChild>,
    opened: GateState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateState {
    Closed,
    Open,
}

impl GatedSignals {
    fn record(&self, event: Event) {
        match self.log.send(event) {
            Ok(()) | Err(_) => {}
        }
    }
}

impl GroupSignals for GatedSignals {
    fn kill_group(&mut self, pgid: u32) {
        if self.opened == GateState::Closed {
            match self.gate.recv_timeout(GATE_LIMIT) {
                Ok(()) => {}
                Err(_) => self.record(Event::GateTimedOut),
            }
            self.opened = GateState::Open;
        }
        self.record(Event::Kill(pgid));
    }

    fn leader_state(&mut self) -> LeaderState {
        let state = self.child.leader_state();
        self.record(Event::Leader(state));
        state
    }

    fn probe_group(&mut self, pgid: u32) -> GroupProbe {
        let probe = probe_process_group(pgid);
        self.record(Event::Probe(probe));
        probe
    }

    fn pause(&mut self) {
        self.record(Event::Pause);
    }
}

fn collect(log: &mpsc::Receiver<Event>) -> Vec<Event> {
    let mut events = Vec::new();
    while let Ok(event) = log.recv_timeout(GATE_LIMIT) {
        events.push(event);
    }
    events
}

#[test]
fn cancel_returns_before_the_background_sweep_which_rekills_after_leader_exit() {
    let child = Command::new("/bin/sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0_i32)
        .spawn()
        .expect("spawn sleep");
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

    shared.cancel_and_kill_with(signals);
    log_tx.send(Event::CancelReturned).expect("log");
    gate_tx.send(()).expect("open gate");
    {
        let _closed = log_tx;
    }
    let events = collect(&log_rx);

    assert!(shared.is_cancelled());
    assert_eq!(events.first(), Some(&Event::CancelReturned));
    assert!(!events.contains(&Event::GateTimedOut));
    assert_eq!(events.get(1_usize), Some(&Event::Kill(pgid)));
    let exited_at = events
        .iter()
        .position(|event| *event == Event::Leader(LeaderState::Exited))
        .expect("leader exit observed");
    assert_eq!(
        events.get(exited_at.saturating_add(1_usize)..),
        Some(&[Event::Kill(pgid), Event::Probe(GroupProbe::Vacant)][..])
    );
    assert!(
        events
            .iter()
            .all(|event| !matches_other_group(*event, pgid)),
        "every kill must target the child's own group"
    );
}

fn matches_other_group(event: Event, pgid: u32) -> bool {
    match event {
        Event::Kill(target) => target != pgid,
        Event::CancelReturned
        | Event::GateTimedOut
        | Event::Leader(_)
        | Event::Probe(_)
        | Event::Pause => false,
    }
}

#[test]
fn cancel_after_reap_starts_no_sweep() {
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
    let (_gate_tx, gate_rx) = mpsc::channel::<()>();
    let signals = GatedSignals {
        log: log_tx,
        gate: gate_rx,
        child: Arc::clone(&shared),
        opened: GateState::Open,
    };

    shared.cancel_and_kill_with(signals);

    assert!(shared.is_cancelled());
    assert_eq!(collect(&log_rx), Vec::new());
}

#[test]
fn real_cancel_clears_the_whole_group() {
    let (mut child, _member) = spawn_group_with_background_member();
    let pgid = child.id();
    let mut stdout = child.stdout.take().expect("stdout");
    let shared = SharedChild::new(child);

    shared.cancel_and_kill_nonblocking();

    let mut rest = Vec::new();
    let _bytes = stdout.read_to_end(&mut rest).expect("stdout reaches eof");
    assert_eq!(wait_until_vacant(pgid), GroupProbe::Vacant);
    assert_eq!(shared.leader_state(), LeaderState::Exited);
}

fn wait_until_vacant(pgid: u32) -> GroupProbe {
    let (_keep, wait) = mpsc::channel::<()>();
    let mut last = probe_process_group(pgid);
    for _attempt in 0_u32..500_u32 {
        if last == GroupProbe::Vacant {
            break;
        }
        match wait.recv_timeout(Duration::from_millis(10_u64)) {
            Ok(()) | Err(_) => {}
        }
        last = probe_process_group(pgid);
    }
    last
}
