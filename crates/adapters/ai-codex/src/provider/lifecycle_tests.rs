use super::{
    ActiveRuns, CodexEventStream, ReaderMessage, RunGuard, RunProcess, SignalOutcome, StopRequest,
    StreamClosed, create_work_dir,
};
use application::AiRunId;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};

static COUNTER: AtomicU64 = AtomicU64::new(1_u64);

struct Started {
    guard: RunGuard,
    process: Arc<RunProcess>,
    work_dir: PathBuf,
}

fn work_root(label: &str) -> PathBuf {
    let seq = COUNTER.fetch_add(1_u64, Ordering::Relaxed);
    PathBuf::from("/tmp").join(format!(
        "sc-codex-life-{}-{seq}-{label}",
        std::process::id()
    ))
}

fn run_id(id: &str) -> AiRunId {
    AiRunId::try_new(id).expect("id")
}

fn start(root: &Path, runs: Option<(&ActiveRuns, &AiRunId)>) -> Started {
    let work_dir = create_work_dir(root).expect("work dir");
    let child = Command::new("/bin/sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0_i32)
        .spawn()
        .expect("sleep");
    let process = RunProcess::new(child.id());
    let registration = runs.map(|(active, run)| active.register(run, &process));
    Started {
        guard: RunGuard {
            child,
            process: Arc::clone(&process),
            registration,
            work_dir: work_dir.clone(),
        },
        process,
        work_dir,
    }
}

fn open_stream(process: &Arc<RunProcess>) -> (mpsc::SyncSender<ReaderMessage>, CodexEventStream) {
    let (tx, rx) = mpsc::sync_channel(1_usize);
    (
        tx,
        CodexEventStream {
            rx,
            process: Arc::clone(process),
            closed: StreamClosed::No,
        },
    )
}

fn remove_root(root: &Path) {
    match std::fs::remove_dir_all(root) {
        Ok(()) | Err(_) => {}
    }
}

#[test]
fn a_reaped_process_is_never_signalled_again() {
    let root = work_root("reaped");
    let mut started = start(&root, None);
    assert_eq!(started.process.kill(), SignalOutcome::Sent);
    assert_eq!(started.guard.finish(), StopRequest::NotRequested);
    assert_eq!(started.process.kill(), SignalOutcome::NotSent);
    assert_eq!(started.process.interrupt(), SignalOutcome::NotSent);
    assert_eq!(started.guard.finish(), StopRequest::NotRequested);
    remove_root(&root);
}

#[test]
fn an_interrupt_before_the_reap_is_reported_by_the_reap() {
    let root = work_root("interrupted");
    let mut started = start(&root, None);
    assert_eq!(started.process.interrupt(), SignalOutcome::Sent);
    assert_eq!(started.guard.finish(), StopRequest::Interrupted);
    assert_eq!(started.process.interrupt(), SignalOutcome::NotSent);
    remove_root(&root);
}

#[test]
fn a_finished_run_leaves_no_registration_and_no_work_dir() {
    let root = work_root("finished");
    let runs = ActiveRuns::default();
    let run = run_id("run-a");
    let mut started = start(&root, Some((&runs, &run)));
    assert!(runs.find(&run).is_some(), "실행 중에는 등록돼 있다");
    assert_eq!(started.guard.finish(), StopRequest::NotRequested);
    assert!(runs.find(&run).is_none(), "끝난 실행은 등록이 지워진다");
    assert_eq!(runs.interrupt(&run), SignalOutcome::NotSent);
    assert!(!started.work_dir.exists(), "작업 폴더 삭제");
    remove_root(&root);
}

#[test]
fn dropping_the_guard_without_finishing_still_releases_everything() {
    let root = work_root("dropped");
    let runs = ActiveRuns::default();
    let run = run_id("run-a");
    let Started {
        guard,
        process,
        work_dir,
    } = start(&root, Some((&runs, &run)));
    {
        let _abandoned = guard;
    }
    assert!(runs.find(&run).is_none(), "버려진 실행도 등록이 지워진다");
    assert_eq!(process.kill(), SignalOutcome::NotSent, "자식을 거뒀다");
    assert!(!work_dir.exists(), "작업 폴더 삭제");
    remove_root(&root);
}

#[test]
fn an_earlier_run_finishing_keeps_the_newer_registration_of_the_same_id() {
    let root = work_root("same-id");
    let runs = ActiveRuns::default();
    let run = run_id("run-a");
    let mut earlier = start(&root, Some((&runs, &run)));
    let mut newer = start(&root, Some((&runs, &run)));
    assert_eq!(earlier.guard.finish(), StopRequest::NotRequested);
    let found = runs.find(&run).expect("새 실행의 등록은 남는다");
    assert!(Arc::ptr_eq(&found, &newer.process));
    assert_eq!(runs.interrupt(&run), SignalOutcome::Sent);
    assert_eq!(newer.guard.finish(), StopRequest::Interrupted);
    assert!(runs.find(&run).is_none());
    remove_root(&root);
}

#[test]
fn dropping_the_stream_after_an_interrupted_run_was_reaped_sends_no_signal() {
    let root = work_root("drop-after");
    let runs = ActiveRuns::default();
    let run = run_id("run-a");
    let mut started = start(&root, Some((&runs, &run)));
    let (_tx, mut stream) = open_stream(&started.process);
    assert_eq!(runs.interrupt(&run), SignalOutcome::Sent);
    assert_eq!(started.guard.finish(), StopRequest::Interrupted);
    assert_eq!(stream.stop_if_open(), SignalOutcome::NotSent);
    remove_root(&root);
}

#[test]
fn dropping_an_open_stream_of_a_live_run_signals_once() {
    let root = work_root("drop-live");
    let mut started = start(&root, None);
    let (_tx, mut stream) = open_stream(&started.process);
    assert_eq!(stream.stop_if_open(), SignalOutcome::Sent);
    assert_eq!(stream.stop_if_open(), SignalOutcome::NotSent);
    assert_eq!(started.guard.finish(), StopRequest::NotRequested);
    remove_root(&root);
}
