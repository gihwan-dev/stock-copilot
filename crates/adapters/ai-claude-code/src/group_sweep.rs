use crate::process::{ProcessSignal, send_signal_to_process_group};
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

pub(crate) fn probe_process_group(pgid: u32) -> GroupProbe {
    if pgid == 0_u32 {
        return GroupProbe::Vacant;
    }
    let target = format!("-{pgid}");
    let outcome = Command::new("/bin/kill")
        .env_clear()
        .args(["-s", "0", "--", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match outcome {
        Ok(status) if status.success() => GroupProbe::Occupied,
        Ok(_) => GroupProbe::Vacant,
        Err(_) => GroupProbe::Unknown,
    }
}

pub(crate) struct SweepPause {
    _keep: mpsc::Sender<()>,
    wait: mpsc::Receiver<()>,
}

impl std::fmt::Debug for SweepPause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SweepPause").finish_non_exhaustive()
    }
}

impl SweepPause {
    pub(crate) fn new() -> Self {
        let (keep, wait) = mpsc::channel::<()>();
        Self { _keep: keep, wait }
    }

    pub(crate) fn step(&self) {
        match self.wait.recv_timeout(Duration::from_millis(SWEEP_STEP_MS)) {
            Ok(()) | Err(_) => {}
        }
    }
}

#[derive(Debug)]
pub(crate) struct ReapedLeaderSignals {
    pause: SweepPause,
}

impl ReapedLeaderSignals {
    pub(crate) fn new() -> Self {
        Self {
            pause: SweepPause::new(),
        }
    }
}

impl GroupSignals for ReapedLeaderSignals {
    fn kill_group(&mut self, pgid: u32) {
        send_signal_to_process_group(pgid, ProcessSignal::Kill);
    }

    fn leader_state(&mut self) -> LeaderState {
        LeaderState::Exited
    }

    fn probe_group(&mut self, pgid: u32) -> GroupProbe {
        probe_process_group(pgid)
    }

    fn pause(&mut self) {
        self.pause.step();
    }
}

pub(crate) fn sweep_reaped_group(pgid: u32) -> SweepOutcome {
    sweep_group(&mut ReapedLeaderSignals::new(), pgid, SWEEP_ATTEMPTS)
}

#[cfg(test)]
mod tests;
