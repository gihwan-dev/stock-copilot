use super::{
    ClaudeCodeConfig, ClaudeCodeProvider, ClaudeWarmInner, ClaudeWarmResources, RecordCleanup,
};
use crate::command::HostEnvironment;
use crate::decoder::ClaudeEventDecoder;
use crate::process::{ChildLiveness, spawn_isolated_child};
use application::{
    AiRunId, AnalysisPrompt, ModelSelection, ReasoningEffort, RunInput, RunKind, RunPurpose,
    RunSpec,
};
use std::collections::BTreeSet;
use std::fs;
use std::io::BufReader;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static UNIT_TEST_SEQ: AtomicU64 = AtomicU64::new(1_u64);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let seq = UNIT_TEST_SEQ.fetch_add(1_u64, Ordering::Relaxed);
        let dir = PathBuf::from("/tmp").join(format!(
            "sc-claude-warm-unit-{}-{seq}-{label}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

fn pid_is_alive_or_zombie(pid: u32) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn spawn_test_warm_inner(
    dir: &Path,
    projects_dir: &Path,
    run_id: &str,
) -> (ClaudeWarmInner, u32, PathBuf, PathBuf) {
    let script_path = dir.join("sleep-child.sh");
    fs::write(&script_path, "#!/bin/sh\nsleep 30\n").expect("write script");
    fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755_u32)).expect("chmod");
    let work_root = dir.join("work");
    fs::create_dir_all(&work_root).expect("work root");
    fs::create_dir_all(projects_dir).expect("projects dir");
    let mcp_config = dir.join("mcp.json");
    fs::write(&mcp_config, "{}").expect("mcp config");
    let host_env = HostEnvironment::new_clean(
        dir.to_string_lossy().into_owned(),
        String::from("/usr/bin:/bin"),
        String::from("tester"),
        Some(String::from("tester")),
        dir.to_string_lossy().into_owned(),
    );
    let config = ClaudeCodeConfig::new(
        script_path,
        work_root,
        String::from("stock"),
        BTreeSet::from([String::from("mcp__stock__get_portfolio")]),
        BTreeSet::from([String::from("cc-plugin-privacy")]),
    )
    .expect("config")
    .with_host_environment(host_env)
    .with_cli_projects_dir(projects_dir.to_path_buf())
    .with_mcp_config(
        mcp_config,
        application::SecretValue::new(b"unit-token".to_vec()),
    )
    .with_preflight_reap_grace_ms(100_u64);
    let provider = ClaudeCodeProvider::new(config);
    let spec = RunSpec::new(
        AiRunId::try_new(run_id).expect("run id"),
        RunInput::Analysis(AnalysisPrompt::try_new("prewarm").expect("prompt")),
        ModelSelection::Default,
        ReasoningEffort::Default,
        RunPurpose::Chat,
    );
    let (raw_workspace, spawn_spec, _token_inclusion) =
        provider.prepare_spawn(&spec).expect("prepare spawn");
    let spawned = spawn_isolated_child(&spawn_spec, None).expect("spawn child");
    let pid = *spawned.pid.expect("pid").as_u32();
    let workspace = Arc::new(raw_workspace);
    let work_dir = workspace.work_dir().to_path_buf();
    let project_trace = projects_dir.join(crate::chat_session::encode_claude_project_dir_name(
        &work_dir,
    ));
    fs::create_dir_all(&project_trace).expect("project trace");
    let record_cleanup = RecordCleanup::new(Some(projects_dir.to_path_buf()), &workspace);
    let inner = ClaudeWarmInner::new(ClaudeWarmResources {
        shared: spawned.shared,
        stdin: spawned.stdin,
        reader: BufReader::new(spawned.stdout),
        decoder: ClaudeEventDecoder::new(provider.config().expectation_for(RunKind::Analysis)),
        workspace,
        record_cleanup,
        preflight_reap_grace_ms: 100_u64,
    });
    (inner, pid, work_dir, project_trace)
}

#[test]
fn claude_warm_inner_drop_kills_child_and_cleans_workspace_and_project_records() {
    let dir = TempDirGuard::new("inner-drop");
    let projects_dir = dir.path().join("claude-projects");
    let (inner, pid, work_dir, project_trace) =
        spawn_test_warm_inner(dir.path(), &projects_dir, "unit-inner-drop");
    assert!(pid_is_alive_or_zombie(pid));
    assert!(work_dir.exists());
    assert!(project_trace.exists());
    {
        let _dropped = inner;
    }
    assert!(
        !pid_is_alive_or_zombie(pid),
        "dropping ClaudeWarmInner must kill and reap child process"
    );
    assert!(
        !work_dir.exists(),
        "dropping ClaudeWarmInner must clean 0700 work dir"
    );
    assert!(
        !project_trace.exists(),
        "dropping ClaudeWarmInner must clean CLI project records"
    );
}

#[test]
fn claude_warm_inner_disarm_skips_drop_cleanup_until_reader_owns_resources() {
    let dir = TempDirGuard::new("inner-disarm");
    let projects_dir = dir.path().join("claude-projects");
    let (inner, pid, work_dir, project_trace) =
        spawn_test_warm_inner(dir.path(), &projects_dir, "unit-inner-disarm");
    let resources = inner
        .disarm_into_resources()
        .expect("armed ClaudeWarmInner must yield resources");
    assert_eq!(resources.shared.check_liveness(), ChildLiveness::Alive);
    assert!(work_dir.exists(), "disarmed drop must preserve work dir");
    assert!(
        project_trace.exists(),
        "disarmed drop must preserve project trace"
    );
    {
        let _closed_stdin = resources.stdin;
        let _closed_reader = resources.reader;
    }
    let _reaped = resources.shared.kill_and_reap_blocking();
    resources.workspace.cleanup();
    resources.record_cleanup.run();
    assert!(!pid_is_alive_or_zombie(pid));
    assert!(!work_dir.exists());
    assert!(!project_trace.exists());
}
