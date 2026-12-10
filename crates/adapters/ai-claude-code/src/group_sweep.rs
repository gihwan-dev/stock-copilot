use crate::process::ProcessSignal;
use std::process::{Command, Stdio};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

pub(crate) const SWEEP_ATTEMPTS: u32 = 100_u32;

const SWEEP_STEP_MS: u64 = 10_u64;
const INIT_PROCESS_ID: u32 = 1_u32;
const HIGHEST_PROCESS_ID: u32 = 2_147_483_647_u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GroupTarget(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupRefusal {
    Unset,
    Init,
    OutOfRange,
    OwnProcess,
    OwnGroup,
}

impl GroupTarget {
    pub(crate) fn try_new(pgid: u32) -> Result<Self, GroupRefusal> {
        let own_pid = std::process::id();
        let own = own_group();
        let target = Self::check(pgid, own_pid, own)?;
        if own.is_none() {
            match pgrep_group(pgid).map(|listing| membership_in(&listing, own_pid)) {
                Some(Membership::Listed) | None => return Err(GroupRefusal::OwnGroup),
                Some(Membership::Absent) => {}
            }
        }
        Ok(target)
    }

    pub(crate) fn for_spawned_child(pid: u32) -> Result<Self, GroupRefusal> {
        Self::check(pid, std::process::id(), own_group())
    }

    fn check(pgid: u32, own_pid: u32, own_group: Option<u32>) -> Result<Self, GroupRefusal> {
        if pgid == 0_u32 {
            return Err(GroupRefusal::Unset);
        }
        if pgid == INIT_PROCESS_ID {
            return Err(GroupRefusal::Init);
        }
        if pgid > HIGHEST_PROCESS_ID {
            return Err(GroupRefusal::OutOfRange);
        }
        if pgid == own_pid {
            return Err(GroupRefusal::OwnProcess);
        }
        if own_group == Some(pgid) {
            return Err(GroupRefusal::OwnGroup);
        }
        Ok(Self(pgid))
    }

    pub(crate) const fn id(self) -> u32 {
        self.0
    }
}

pub(crate) fn learn_own_group() {
    let _known = own_group();
}

pub(crate) fn own_group() -> Option<u32> {
    static OWN_GROUP: OnceLock<u32> = OnceLock::new();
    if let Some(known) = OWN_GROUP.get() {
        return Some(*known);
    }
    let output = Command::new("/bin/ps")
        .env_clear()
        .args(["-o", "pgid=", "-p", &std::process::id().to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let group: u32 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .ok()?;
    Some(*OWN_GROUP.get_or_init(|| group))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Membership {
    Listed,
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupProbe {
    Occupied,
    Vacant,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeaderStatus {
    Live,
    Exited,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SweepOutcome {
    Vacant,
    BudgetSpent,
}

pub(crate) trait GroupSignals {
    fn signal(&mut self, group: GroupTarget, signal: ProcessSignal);
    fn probe(&mut self, group: GroupTarget) -> GroupProbe;
    fn pause(&mut self);
}

pub(crate) fn sweep_group<S: GroupSignals>(
    signals: &mut S,
    group: GroupTarget,
    attempts: u32,
) -> SweepOutcome {
    for _attempt in 0_u32..attempts {
        match signals.probe(group) {
            GroupProbe::Vacant => return SweepOutcome::Vacant,
            GroupProbe::Occupied | GroupProbe::Unknown => {}
        }
        signals.signal(group, ProcessSignal::Kill);
        signals.pause();
    }
    SweepOutcome::BudgetSpent
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KillStatus {
    Delivered,
    Refused,
    NotRun,
}

fn run_kill(signal: &str, operand: &str) -> KillStatus {
    let outcome = Command::new("/bin/kill")
        .env_clear()
        .args(["-s", signal, "--", operand])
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

pub(crate) fn signal_group(group: GroupTarget, signal: ProcessSignal) {
    match run_kill(signal.kill_arg(), &format!("-{}", group.id())) {
        KillStatus::Delivered | KillStatus::Refused | KillStatus::NotRun => {}
    }
}

pub(crate) fn probe_group(group: GroupTarget) -> GroupProbe {
    match run_kill("0", &format!("-{}", group.id())) {
        KillStatus::Delivered => scan_live_members(group),
        KillStatus::Refused => GroupProbe::Vacant,
        KillStatus::NotRun => GroupProbe::Unknown,
    }
}

fn scan_live_members(group: GroupTarget) -> GroupProbe {
    let output = Command::new("/bin/ps")
        .env_clear()
        .args(["-A", "-o", "pgid=", "-o", "stat="])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match output {
        Ok(listing) if listing.status.success() => {
            live_members_in(&String::from_utf8_lossy(&listing.stdout), group)
        }
        Ok(_) | Err(_) => match pgrep_group(group.id()) {
            Some(listing) => listed_members_in(&listing),
            None => GroupProbe::Unknown,
        },
    }
}

fn pgrep_children() -> Option<String> {
    pgrep_listing("-P", std::process::id())
}

fn pgrep_group(id: u32) -> Option<String> {
    pgrep_listing("-g", id)
}

fn pgrep_listing(filter: &str, id: u32) -> Option<String> {
    let output = Command::new("/usr/bin/pgrep")
        .env_clear()
        .args([filter, &id.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    match output.status.code() {
        Some(0_i32 | 1_i32) => Some(String::from_utf8_lossy(&output.stdout).into_owned()),
        Some(_) | None => None,
    }
}

pub(crate) fn listed_members_in(listing: &str) -> GroupProbe {
    if listing.lines().any(|line| !line.trim().is_empty()) {
        GroupProbe::Occupied
    } else {
        GroupProbe::Vacant
    }
}

pub(crate) fn membership_in(listing: &str, pid: u32) -> Membership {
    let wanted = pid.to_string();
    if listing.lines().any(|line| line.trim() == wanted) {
        Membership::Listed
    } else {
        Membership::Absent
    }
}

pub(crate) fn live_members_in(listing: &str, group: GroupTarget) -> GroupProbe {
    let wanted = group.id().to_string();
    let live = listing.lines().any(|line| {
        let mut fields = line.split_whitespace();
        match (fields.next(), fields.next()) {
            (Some(pgid), Some(state)) => pgid == wanted && !state.starts_with('Z'),
            (Some(_) | None, None) | (None, Some(_)) => false,
        }
    });
    if live {
        GroupProbe::Occupied
    } else {
        GroupProbe::Vacant
    }
}

pub(crate) fn leader_status(pid: u32) -> LeaderStatus {
    let output = Command::new("/bin/ps")
        .env_clear()
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let from_ps = output.map_or(LeaderStatus::Unknown, |listing| {
        leader_status_in(&String::from_utf8_lossy(&listing.stdout))
    });
    match from_ps {
        LeaderStatus::Live | LeaderStatus::Exited => from_ps,
        LeaderStatus::Unknown => match pgrep_children().map(|listing| membership_in(&listing, pid))
        {
            Some(Membership::Listed) => LeaderStatus::Live,
            Some(Membership::Absent) => LeaderStatus::Exited,
            None => LeaderStatus::Unknown,
        },
    }
}

pub(crate) fn leader_status_in(listing: &str) -> LeaderStatus {
    match listing.split_whitespace().next() {
        Some(state) if state.starts_with('Z') => LeaderStatus::Exited,
        Some(_) => LeaderStatus::Live,
        None => LeaderStatus::Unknown,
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
pub(crate) struct OwnedLeaderSignals {
    pause: SweepPause,
}

impl OwnedLeaderSignals {
    pub(crate) fn new() -> Self {
        Self {
            pause: SweepPause::new(),
        }
    }
}

impl GroupSignals for OwnedLeaderSignals {
    fn signal(&mut self, group: GroupTarget, signal: ProcessSignal) {
        signal_group(group, signal);
    }

    fn probe(&mut self, group: GroupTarget) -> GroupProbe {
        probe_group(group)
    }

    fn pause(&mut self) {
        self.pause.step();
    }
}

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeadlineState {
    Pending,
    Reached,
}

pub(crate) enum WallDeadline {
    Timer {
        reached: mpsc::Receiver<()>,
        _release: mpsc::Sender<()>,
    },
    Steps {
        waited_ms: u64,
        limit_ms: u64,
        _keep: mpsc::Sender<()>,
        pause: mpsc::Receiver<()>,
    },
}

impl WallDeadline {
    pub(crate) fn start(limit_ms: u64) -> Self {
        let (reached_tx, reached) = mpsc::channel::<()>();
        let (release, release_rx) = mpsc::channel::<()>();
        let spawned = std::thread::Builder::new()
            .name(String::from("cli-wall-deadline"))
            .spawn(move || run_wall_timer(&release_rx, &reached_tx, limit_ms));
        if spawned.is_ok() {
            return Self::Timer {
                reached,
                _release: release,
            };
        }
        let (keep, pause) = mpsc::channel::<()>();
        Self::Steps {
            waited_ms: 0_u64,
            limit_ms,
            _keep: keep,
            pause,
        }
    }

    pub(crate) fn wait_step(&mut self, step_ms: u64) -> DeadlineState {
        let step = Duration::from_millis(step_ms);
        match self {
            Self::Timer { reached, .. } => match reached.recv_timeout(step) {
                Err(mpsc::RecvTimeoutError::Timeout) => DeadlineState::Pending,
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => DeadlineState::Reached,
            },
            Self::Steps {
                waited_ms,
                limit_ms,
                pause,
                ..
            } => {
                if *waited_ms >= *limit_ms {
                    return DeadlineState::Reached;
                }
                match pause.recv_timeout(step) {
                    Ok(()) | Err(_) => {}
                }
                *waited_ms = waited_ms.saturating_add(step_ms);
                DeadlineState::Pending
            }
        }
    }
}

fn run_wall_timer(release: &mpsc::Receiver<()>, reached: &mpsc::Sender<()>, limit_ms: u64) {
    if release.recv_timeout(Duration::from_millis(limit_ms)) == Err(mpsc::RecvTimeoutError::Timeout)
    {
        match reached.send(()) {
            Ok(()) | Err(_) => {}
        }
    }
}
