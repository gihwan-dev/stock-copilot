use super::{RunProcess, SignalOutcome, StopRequest};
use crate::group_sweep::{GroupProbe, GroupSignals, LeaderState, probe_process_group};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const GATE_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    KillReturned,
    GateTimedOut,
    Kill(u32),
    Leader(LeaderState),
    Probe(GroupProbe),
    Pause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateState {
    Closed,
    Open,
}

struct GatedSignals {
    log: mpsc::Sender<Event>,
    gate: mpsc::Receiver<()>,
    opened: GateState,
    leader: VecDeque<LeaderState>,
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
        let state = match self.leader.pop_front() {
            Some(next) => next,
            None => LeaderState::Exited,
        };
        self.record(Event::Leader(state));
        state
    }

    fn probe_group(&mut self, _pgid: u32) -> GroupProbe {
        self.record(Event::Probe(GroupProbe::Vacant));
        GroupProbe::Vacant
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
fn kill_returns_before_the_background_sweep_which_rekills_after_leader_exit() {
    let mut child = spawn_sleep();
    let pgid = child.id();
    let process = RunProcess::new(pgid);
    let (log_tx, log_rx) = mpsc::channel::<Event>();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let signals = GatedSignals {
        log: log_tx.clone(),
        gate: gate_rx,
        opened: GateState::Closed,
        leader: VecDeque::from([LeaderState::Running, LeaderState::Exited]),
    };

    assert_eq!(process.kill_with(signals), SignalOutcome::Sent);
    log_tx.send(Event::KillReturned).expect("log");
    gate_tx.send(()).expect("open gate");
    {
        let _closed = log_tx;
    }
    let events = collect(&log_rx);
    assert_eq!(process.reap(&mut child), StopRequest::NotRequested);

    assert_eq!(
        events,
        vec![
            Event::KillReturned,
            Event::Kill(pgid),
            Event::Leader(LeaderState::Running),
            Event::Pause,
            Event::Kill(pgid),
            Event::Leader(LeaderState::Exited),
            Event::Kill(pgid),
            Event::Probe(GroupProbe::Vacant),
        ]
    );
}

#[test]
fn kill_after_reap_starts_no_sweep() {
    let mut child = spawn_sleep();
    let process = RunProcess::new(child.id());
    assert_eq!(process.reap(&mut child), StopRequest::NotRequested);
    let (log_tx, log_rx) = mpsc::channel::<Event>();
    let (_gate_tx, gate_rx) = mpsc::channel::<()>();
    let signals = GatedSignals {
        log: log_tx,
        gate: gate_rx,
        opened: GateState::Open,
        leader: VecDeque::new(),
    };

    assert_eq!(process.kill_with(signals), SignalOutcome::NotSent);

    assert_eq!(collect(&log_rx), Vec::new());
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

#[test]
fn real_interrupt_clears_the_whole_group_and_reap_leaves_it_vacant() {
    let (mut child, _member) = spawn_group_with_background_member();
    let pgid = child.id();
    let mut stdout = child.stdout.take().expect("stdout");
    let process = RunProcess::new(pgid);

    assert_eq!(process.interrupt(), SignalOutcome::Sent);

    let mut rest = Vec::new();
    let _bytes = stdout.read_to_end(&mut rest).expect("stdout reaches eof");
    assert_eq!(process.reap(&mut child), StopRequest::Interrupted);
    assert_eq!(wait_until_vacant(pgid), GroupProbe::Vacant);
}

#[test]
fn real_kill_clears_the_whole_group() {
    let (mut child, _member) = spawn_group_with_background_member();
    let pgid = child.id();
    let mut stdout = child.stdout.take().expect("stdout");
    let process = RunProcess::new(pgid);

    assert_eq!(process.kill(), SignalOutcome::Sent);

    let mut rest = Vec::new();
    let _bytes = stdout.read_to_end(&mut rest).expect("stdout reaches eof");
    assert_eq!(process.reap(&mut child), StopRequest::NotRequested);
    assert_eq!(wait_until_vacant(pgid), GroupProbe::Vacant);
}
