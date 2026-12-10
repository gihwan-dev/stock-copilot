use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

pub(crate) const SWEEP_ATTEMPTS: u32 = 100_u32;

const SWEEP_STEP_MS: u64 = 10_u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeaderState {
    Running,
    Exited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupProbe {
    Occupied,
    Vacant,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SweepOutcome {
    Vacant,
    BudgetSpent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KillTarget {
    Group,
    Leader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KillStatus {
    Delivered,
    Refused,
    NotRun,
}

pub(crate) trait GroupSignals {
    fn kill_group(&mut self, pgid: u32);
    fn leader_state(&mut self) -> LeaderState;
    fn probe_group(&mut self, pgid: u32) -> GroupProbe;
    fn pause(&mut self);
}

pub(crate) fn sweep_group<S: GroupSignals>(
    signals: &mut S,
    pgid: u32,
    attempts: u32,
) -> SweepOutcome {
    for _attempt in 0_u32..attempts {
        signals.kill_group(pgid);
        match signals.leader_state() {
            LeaderState::Running => {
                signals.pause();
                continue;
            }
            LeaderState::Exited => {}
        }
        signals.kill_group(pgid);
        match signals.probe_group(pgid) {
            GroupProbe::Vacant => return SweepOutcome::Vacant,
            GroupProbe::Occupied | GroupProbe::Unknown => signals.pause(),
        }
    }
    SweepOutcome::BudgetSpent
}

fn run_kill(signal: &str, pid: u32, target: KillTarget) -> KillStatus {
    if pid == 0_u32 {
        return KillStatus::Refused;
    }
    let operand = match target {
        KillTarget::Group => format!("-{pid}"),
        KillTarget::Leader => format!("{pid}"),
    };
    let outcome = Command::new("/bin/kill")
        .env_clear()
        .args(["-s", signal, "--", &operand])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match outcome {
        Ok(status) if status.success() => KillStatus::Delivered,
        Ok(_) => KillStatus::Refused,
        Err(_) => KillStatus::NotRun,
    }
}

pub(crate) fn signal_process_group(pgid: u32, signal: &str) {
    match run_kill(signal, pgid, KillTarget::Group) {
        KillStatus::Delivered | KillStatus::Refused | KillStatus::NotRun => {}
    }
}

pub(crate) fn probe_process_group(pgid: u32) -> GroupProbe {
    match run_kill("0", pgid, KillTarget::Group) {
        KillStatus::Delivered => GroupProbe::Occupied,
        KillStatus::Refused => GroupProbe::Vacant,
        KillStatus::NotRun => GroupProbe::Unknown,
    }
}

pub(crate) fn probe_leader(pid: u32) -> LeaderState {
    match run_kill("0", pid, KillTarget::Leader) {
        KillStatus::Delivered | KillStatus::NotRun => LeaderState::Running,
        KillStatus::Refused => LeaderState::Exited,
    }
}

struct SweepPause {
    _keep: mpsc::Sender<()>,
    wait: mpsc::Receiver<()>,
}

impl SweepPause {
    fn new() -> Self {
        let (keep, wait) = mpsc::channel::<()>();
        Self { _keep: keep, wait }
    }

    fn step(&self) {
        match self.wait.recv_timeout(Duration::from_millis(SWEEP_STEP_MS)) {
            Ok(()) | Err(_) => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeaderWatch {
    Probed(u32),
    Reaped,
}

pub(crate) struct ProcessGroupSignals {
    leader: LeaderWatch,
    pause: SweepPause,
}

impl std::fmt::Debug for ProcessGroupSignals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessGroupSignals")
            .field("leader", &self.leader)
            .finish_non_exhaustive()
    }
}

impl ProcessGroupSignals {
    pub(crate) fn probing_leader(pid: u32) -> Self {
        Self {
            leader: LeaderWatch::Probed(pid),
            pause: SweepPause::new(),
        }
    }

    pub(crate) fn after_reap() -> Self {
        Self {
            leader: LeaderWatch::Reaped,
            pause: SweepPause::new(),
        }
    }
}

impl GroupSignals for ProcessGroupSignals {
    fn kill_group(&mut self, pgid: u32) {
        signal_process_group(pgid, "KILL");
    }

    fn leader_state(&mut self) -> LeaderState {
        match self.leader {
            LeaderWatch::Probed(pid) => probe_leader(pid),
            LeaderWatch::Reaped => LeaderState::Exited,
        }
    }

    fn probe_group(&mut self, pgid: u32) -> GroupProbe {
        probe_process_group(pgid)
    }

    fn pause(&mut self) {
        self.pause.step();
    }
}

pub(crate) fn spawn_group_sweep<S>(pgid: u32, mut signals: S)
where
    S: GroupSignals + Send + 'static,
{
    let spawned = std::thread::Builder::new()
        .name(String::from("codex-group-sweep"))
        .spawn(
            move || match sweep_group(&mut signals, pgid, SWEEP_ATTEMPTS) {
                SweepOutcome::Vacant | SweepOutcome::BudgetSpent => {}
            },
        );
    match spawned {
        Ok(_) | Err(_) => {}
    }
}

pub(crate) fn sweep_reaped_group(pgid: u32) -> SweepOutcome {
    sweep_group(&mut ProcessGroupSignals::after_reap(), pgid, SWEEP_ATTEMPTS)
}

#[cfg(test)]
mod tests;
