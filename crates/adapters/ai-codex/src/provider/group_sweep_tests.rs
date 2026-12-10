use super::{CodexWarmLiveness, RunProcess, SignalOutcome, StopRequest};
use crate::group_sweep::{
    GroupProbe, GroupSignals, GroupTarget, LeaderStatus, OwnedLeaderSignals, ProcessSignal,
    probe_group,
};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const GATE_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    ProbeEntered,
    GateTimedOut,
    Signal(u32, ProcessSignal),
    Dropped(ProcessSignal),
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
}

impl GatedSignals {
    fn record(&self, event: Event) {
        match self.log.send(event) {
            Ok(()) | Err(_) => {}
        }
    }
}

impl GroupSignals for GatedSignals {
    fn signal(&mut self, group: GroupTarget, signal: ProcessSignal) {
        self.record(Event::Signal(group.id(), signal));
    }

    fn probe(&mut self, _group: GroupTarget) -> GroupProbe {
        if self.opened == GateState::Closed {
            self.record(Event::ProbeEntered);
            match self.gate.recv_timeout(GATE_LIMIT) {
                Ok(()) => {}
                Err(_) => self.record(Event::GateTimedOut),
            }
            self.opened = GateState::Open;
        }
        self.record(Event::Probe(GroupProbe::Occupied));
        GroupProbe::Occupied
    }

    fn pause(&mut self) {
        self.record(Event::Pause);
    }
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
                Event::ProbeEntered
                | Event::GateTimedOut
                | Event::Signal(..)
                | Event::Dropped(_)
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

fn spawn_group(script: &str) -> (Child, BufReader<ChildStdout>) {
    let mut child = Command::new("/bin/sh")
        .args(["-c", script])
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

fn spawn_group_with_background_member() -> (Child, BufReader<ChildStdout>) {
    spawn_group("sleep 30 & echo $!; wait")
}

fn drain(mut stdout: BufReader<ChildStdout>) {
    let mut rest = Vec::new();
    let _bytes = stdout.read_to_end(&mut rest).expect("stdout reaches eof");
}

#[test]
fn kill_returns_at_once_starts_one_sweeper_and_the_sweeper_goes_quiet_after_reap() {
    let mut child = spawn_sleep();
    let pgid = child.id();
    let process = RunProcess::new(pgid);
    let (log_tx, log_rx) = mpsc::channel::<Event>();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let (second_tx, second_rx) = mpsc::channel::<Event>();
    let signals = GatedSignals {
        log: log_tx.clone(),
        gate: gate_rx,
        opened: GateState::Closed,
    };

    assert_eq!(process.kill_with(signals), SignalOutcome::Sent);
    assert_eq!(
        log_rx.recv_timeout(GATE_LIMIT),
        Ok(Event::Signal(pgid, ProcessSignal::Kill))
    );
    assert_eq!(log_rx.recv_timeout(GATE_LIMIT), Ok(Event::ProbeEntered));
    assert_eq!(
        process.kill_with(RecordingSignals { log: second_tx }),
        SignalOutcome::Sent
    );
    assert_eq!(process.reap(&mut child), StopRequest::NotRequested);
    gate_tx.send(()).expect("sweeper still waits at the gate");
    {
        let _closed = log_tx;
    }

    assert_eq!(
        collect(&second_rx),
        vec![Event::Signal(pgid, ProcessSignal::Kill)]
    );
    assert_eq!(
        collect(&log_rx),
        vec![Event::Probe(GroupProbe::Occupied), Event::Pause]
    );
    assert_eq!(process.kill(), SignalOutcome::NotSent);
}

#[test]
fn kill_after_reap_sends_nothing_and_starts_no_sweeper() {
    let mut child = spawn_sleep();
    let process = RunProcess::new(child.id());
    assert_eq!(process.reap(&mut child), StopRequest::NotRequested);
    let (log_tx, log_rx) = mpsc::channel::<Event>();

    assert_eq!(
        process.kill_with(RecordingSignals { log: log_tx }),
        SignalOutcome::NotSent
    );

    assert_eq!(collect(&log_rx), Vec::new());
}

#[test]
fn reap_sweeps_a_member_that_missed_the_closing_group_kill() {
    let (mut child, stdout) = spawn_group_with_background_member();
    let process = RunProcess::new(child.id());
    let mut signals = DroppingSignals::new(&[ProcessSignal::Kill]);

    assert_eq!(
        process.reap_with(&mut signals, &mut child),
        StopRequest::NotRequested
    );

    assert_eq!(
        signals.events.first(),
        Some(&Event::Dropped(ProcessSignal::Kill))
    );
    let probes = signals.probes();
    assert_eq!(probes.first(), Some(&GroupProbe::Occupied));
    assert_eq!(probes.last(), Some(&GroupProbe::Vacant));
    drain(stdout);
}

#[test]
fn a_liveness_check_reaps_an_exited_leader_and_no_signal_follows() {
    let mut child = Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0_i32)
        .spawn()
        .expect("spawn sh");
    let process = RunProcess::new(child.id());

    let (_keep, wait) = mpsc::channel::<()>();
    let mut liveness = process.check_alive(&mut child);
    for _attempt in 0_u32..1_000_u32 {
        if liveness == CodexWarmLiveness::Exited {
            break;
        }
        match wait.recv_timeout(Duration::from_millis(10_u64)) {
            Ok(()) | Err(_) => {}
        }
        liveness = process.check_alive(&mut child);
    }

    assert_eq!(liveness, CodexWarmLiveness::Exited);
    assert_eq!(process.kill(), SignalOutcome::NotSent);
    assert_eq!(
        process.signal_while_running(ProcessSignal::Terminate),
        SignalOutcome::NotSent
    );
    assert_eq!(process.reap(&mut child), StopRequest::NotRequested);
}

#[test]
fn the_shutdown_grace_wait_leaves_the_leader_unreaped_so_the_reap_still_clears_its_group() {
    let (mut child, stdout) = spawn_group("(trap '' TERM; exec sleep 30) & echo $!; wait");
    let group = GroupTarget::for_spawned_child(child.id()).expect("child group");
    let process = RunProcess::new(child.id());

    assert_eq!(
        process.signal_while_running(ProcessSignal::Terminate),
        SignalOutcome::Sent
    );
    assert_eq!(
        process.await_leader_exit(&child, 10_000_u64),
        LeaderStatus::Exited
    );
    assert_eq!(probe_group(group), GroupProbe::Occupied);

    assert_eq!(process.reap(&mut child), StopRequest::NotRequested);

    assert_eq!(probe_group(group), GroupProbe::Vacant);
    drain(stdout);
}

#[test]
fn an_interrupt_survives_a_liveness_check_that_reaped_the_child() {
    let mut child = spawn_sleep();
    let process = RunProcess::new(child.id());
    assert_eq!(process.interrupt(), SignalOutcome::Sent);

    let (_keep, wait) = mpsc::channel::<()>();
    let mut liveness = process.check_alive(&mut child);
    for _attempt in 0_u32..1_000_u32 {
        if liveness == CodexWarmLiveness::Exited {
            break;
        }
        match wait.recv_timeout(Duration::from_millis(10_u64)) {
            Ok(()) | Err(_) => {}
        }
        liveness = process.check_alive(&mut child);
    }

    assert_eq!(liveness, CodexWarmLiveness::Exited);
    assert_eq!(process.interrupt(), SignalOutcome::NotSent);
    assert_eq!(process.reap(&mut child), StopRequest::Interrupted);
}

#[test]
fn real_interrupt_clears_the_whole_group() {
    let (mut child, stdout) = spawn_group_with_background_member();
    let process = RunProcess::new(child.id());

    assert_eq!(process.interrupt(), SignalOutcome::Sent);

    drain(stdout);
    assert_eq!(process.reap(&mut child), StopRequest::Interrupted);
}

#[test]
fn real_kill_clears_the_whole_group() {
    let (mut child, stdout) = spawn_group_with_background_member();
    let process = RunProcess::new(child.id());

    assert_eq!(process.kill(), SignalOutcome::Sent);

    drain(stdout);
    assert_eq!(process.reap(&mut child), StopRequest::NotRequested);
}
