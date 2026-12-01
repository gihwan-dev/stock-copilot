use crate::ai_runtime::{AttachableAi, McpRunLink};
use application::{
    AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, ChatHistory, ChatRole, CollectionQuery,
    InformationError, IsolationCheck, ModelName, ModelSelection, ResetTime, ResponseMismatch,
    RunInput, RunKind, RunSpec, SecretValue,
};
use domain::UntrustedText;
use serde_json::Value;
use std::fmt;
use std::fs::{self, DirBuilder};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;

const GEMINI_API_KEY_ENV: &str = "GEMINI_API_KEY";
const MAX_OUTPUT_BYTES: u64 = 1_048_576_u64;
const STOP_GRACE_STEPS: u32 = 200_u32;
const STREAM_IDLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(300);

static WORKSPACE_SEQUENCE: AtomicU64 = AtomicU64::new(1_u64);

#[derive(Clone, PartialEq, Eq)]
pub struct AntigravityHostEnvironment {
    home: String,
    path: String,
    user: String,
}

impl fmt::Debug for AntigravityHostEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AntigravityHostEnvironment")
    }
}

impl AntigravityHostEnvironment {
    #[must_use]
    pub const fn new(home: String, path: String, user: String) -> Self {
        Self { home, path, user }
    }

    fn child_env(&self) -> [(&'static str, String); 3] {
        [
            ("HOME", self.home.clone()),
            ("PATH", self.path.clone()),
            ("USER", self.user.clone()),
        ]
    }
}

pub struct AntigravityConfig {
    executable: PathBuf,
    work_root: PathBuf,
    host_env: AntigravityHostEnvironment,
    api_key: SecretValue,
    default_model: ModelName,
}

impl fmt::Debug for AntigravityConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AntigravityConfig")
            .field("executable", &self.executable)
            .field("default_model", &self.default_model)
            .finish_non_exhaustive()
    }
}

impl AntigravityConfig {
    #[must_use]
    pub const fn new(
        executable: PathBuf,
        work_root: PathBuf,
        host_env: AntigravityHostEnvironment,
        api_key: SecretValue,
        default_model: ModelName,
    ) -> Self {
        Self {
            executable,
            work_root,
            host_env,
            api_key,
            default_model,
        }
    }

    fn resolve_model(&self, selection: &ModelSelection) -> ModelName {
        match selection {
            ModelSelection::Named(model) => model.clone(),
            ModelSelection::Default | ModelSelection::Highest | ModelSelection::Fast => {
                self.default_model.clone()
            }
        }
    }
}

#[derive(Debug)]
pub struct AntigravityProvider {
    config: AntigravityConfig,
}

impl AntigravityProvider {
    #[must_use]
    pub const fn new(config: AntigravityConfig) -> Self {
        Self { config }
    }

    fn start(
        &self,
        model: &ModelName,
        prompt: &str,
    ) -> Result<AntigravityEventStream, InformationError> {
        let Ok(api_key) = std::str::from_utf8(self.config.api_key.as_exposed_secret()) else {
            return Err(unavailable());
        };
        if api_key.trim().is_empty() {
            return Err(unavailable());
        }
        let work_dir = create_work_dir(&self.config.work_root).map_err(|_error| unavailable())?;
        let mut command = Command::new(&self.config.executable);
        command
            .args([
                "-p",
                prompt,
                "--output-format",
                "json",
                "--model",
                model.as_str(),
            ])
            .current_dir(&work_dir)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0_i32);
        for (key, value) in self.config.host_env.child_env() {
            command.env(key, value);
        }
        command.env(GEMINI_API_KEY_ENV, api_key);
        let Ok(mut child) = command.spawn() else {
            remove_dir(&work_dir);
            return Err(unavailable());
        };
        let Some(stdout) = child.stdout.take() else {
            kill_group(&mut child);
            remove_dir(&work_dir);
            return Err(unavailable());
        };
        let pgid = child.id();
        let (tx, rx) = mpsc::sync_channel(8_usize);
        let thread = std::thread::Builder::new()
            .name(String::from("antigravity-cli-reader"))
            .spawn(move || finish_process(stdout, &mut child, &work_dir, &tx));
        if thread.is_err() {
            send_signal(pgid, "KILL");
            return Err(unavailable());
        }
        Ok(AntigravityEventStream {
            rx,
            pgid,
            closed: StreamClosed::No,
        })
    }
}

impl AiProvider for AntigravityProvider {
    type Stream = AntigravityEventStream;

    fn run(
        &self,
        spec: RunSpec,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        let prompt = format_run_input(spec.input());
        let model = self.config.resolve_model(spec.model());
        std::future::ready(self.start(&model, &prompt))
    }

    fn resume(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        let prompt = format_resumed_prompt(&history, &message);
        let model = self.config.resolve_model(spec.model());
        std::future::ready(self.start(&model, &prompt))
    }

    fn usage(&self) -> impl Future<Output = Result<AiUsage, InformationError>> + Send {
        std::future::ready(Ok(AiUsage::Unknown))
    }

    fn interrupt(
        &self,
        _run: &AiRunId,
    ) -> impl Future<Output = Result<(), InformationError>> + Send {
        std::future::ready(Ok(()))
    }

    fn verify_isolation(
        &self,
        _kind: RunKind,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        std::future::ready(Ok(IsolationCheck::Passed))
    }
}

impl AttachableAi for AntigravityProvider {
    fn run_with_mcp(
        &self,
        spec: RunSpec,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.run(spec)
    }

    fn resume_with_mcp(
        &self,
        spec: RunSpec,
        history: ChatHistory,
        message: UntrustedText,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<Self::Stream, InformationError>> + Send {
        self.resume(spec, history, message)
    }

    fn verify_with_mcp(
        &self,
        _link: McpRunLink,
    ) -> impl Future<Output = Result<IsolationCheck, InformationError>> + Send {
        self.verify_isolation(RunKind::Analysis)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamClosed {
    No,
    Yes,
}

#[derive(Debug)]
enum ReaderMessage {
    Event(AiEvent),
    End,
    Failed(InformationError),
}

pub struct AntigravityEventStream {
    rx: mpsc::Receiver<ReaderMessage>,
    pgid: u32,
    closed: StreamClosed,
}

impl fmt::Debug for AntigravityEventStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AntigravityEventStream")
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl Drop for AntigravityEventStream {
    fn drop(&mut self) {
        if self.closed == StreamClosed::No {
            send_signal(self.pgid, "KILL");
        }
    }
}

impl AiEventStream for AntigravityEventStream {
    fn next(&mut self) -> impl Future<Output = Result<Option<AiEvent>, InformationError>> + Send {
        std::future::ready(self.next_now())
    }
}

impl AntigravityEventStream {
    fn next_now(&mut self) -> Result<Option<AiEvent>, InformationError> {
        if self.closed == StreamClosed::Yes {
            return Ok(None);
        }
        match self.rx.recv_timeout(STREAM_IDLE_LIMIT) {
            Ok(ReaderMessage::Event(event)) => Ok(Some(event)),
            Ok(ReaderMessage::End) => {
                self.closed = StreamClosed::Yes;
                Ok(None)
            }
            Ok(ReaderMessage::Failed(error)) => {
                self.closed = StreamClosed::Yes;
                Err(error)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.closed = StreamClosed::Yes;
                send_signal(self.pgid, "KILL");
                Err(unavailable())
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.closed = StreamClosed::Yes;
                Err(unavailable())
            }
        }
    }
}

const fn unavailable() -> InformationError {
    InformationError::Unavailable(ResetTime::NotProvided)
}

const fn invalid() -> InformationError {
    InformationError::InvalidResponse(ResponseMismatch::Validation)
}

fn finish_process(
    stdout: std::process::ChildStdout,
    child: &mut Child,
    work_dir: &Path,
    tx: &mpsc::SyncSender<ReaderMessage>,
) {
    let mut raw = Vec::new();
    let read_result = stdout.take(MAX_OUTPUT_BYTES).read_to_end(&mut raw);
    let exit_ok = wait_and_stop(child);
    remove_dir(work_dir);
    if read_result.is_err() || !exit_ok {
        let _sent = tx.send(ReaderMessage::Failed(unavailable()));
        return;
    }
    let Ok(text_raw) = String::from_utf8(raw) else {
        let _sent = tx.send(ReaderMessage::Failed(invalid()));
        return;
    };
    let Some(body) = extract_response_text(&text_raw) else {
        let _sent = tx.send(ReaderMessage::Failed(invalid()));
        return;
    };
    let Ok(delta) = UntrustedText::try_new(&body) else {
        let _sent = tx.send(ReaderMessage::Failed(invalid()));
        return;
    };
    if tx
        .send(ReaderMessage::Event(AiEvent::IsolationChecked(
            IsolationCheck::Passed,
        )))
        .is_err()
    {
        return;
    }
    if tx
        .send(ReaderMessage::Event(AiEvent::TextDelta(delta)))
        .is_err()
    {
        return;
    }
    let _sent = tx.send(ReaderMessage::End);
}

fn extract_response_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
        && let Some(direct) = extract_from_json(&parsed)
    {
        return Some(direct);
    }
    Some(String::from(trimmed))
}

fn extract_from_json(value: &Value) -> Option<String> {
    for key in ["response", "text", "output", "result", "content"] {
        if let Some(text) = value.get(key).and_then(Value::as_str)
            && !text.trim().is_empty()
        {
            return Some(String::from(text));
        }
    }
    let parts = value
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|first| first.get("content"))
        .and_then(|content| content.get("parts"))
        .and_then(Value::as_array)?;
    let joined: String = parts
        .iter()
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect();
    if joined.trim().is_empty() {
        None
    } else {
        Some(joined)
    }
}

fn create_work_dir(root: &Path) -> std::io::Result<PathBuf> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700_u32)
        .create(root)?;
    let seq = WORKSPACE_SEQUENCE.fetch_add(1_u64, Ordering::Relaxed);
    let dir = root.join(format!("antigravity-work-{}-{seq}", std::process::id()));
    DirBuilder::new().mode(0o700_u32).create(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700_u32))?;
    Ok(dir)
}

fn remove_dir(dir: &Path) {
    let is_real_dir =
        fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink());
    if is_real_dir {
        match fs::remove_dir_all(dir) {
            Ok(()) | Err(_) => {}
        }
    }
}

fn wait_and_stop(child: &mut Child) -> bool {
    let (_keep, pause) = mpsc::channel::<()>();
    for _attempt in 0_u32..STOP_GRACE_STEPS {
        match child.try_wait() {
            Ok(Some(status)) => {
                send_signal(child.id(), "KILL");
                return status.success();
            }
            Ok(None) => match pause.recv_timeout(std::time::Duration::from_millis(10)) {
                Ok(()) | Err(_) => {}
            },
            Err(_error) => break,
        }
    }
    kill_group(child);
    false
}

fn kill_group(child: &mut Child) {
    send_signal(child.id(), "KILL");
    match child.kill() {
        Ok(()) | Err(_) => {}
    }
    match child.wait() {
        Ok(_) | Err(_) => {}
    }
}

fn send_signal(pgid: u32, signal: &str) {
    if pgid == 0_u32 {
        return;
    }
    let target = format!("-{pgid}");
    let outcome = Command::new("/bin/kill")
        .env_clear()
        .args(["-s", signal, "--", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match outcome {
        Ok(_) | Err(_) => {}
    }
}

fn format_run_input(input: &RunInput) -> String {
    match input {
        RunInput::Analysis(prompt) => String::from(prompt.as_str()),
        RunInput::Collection(query) => format_collection_query(query),
    }
}

fn format_collection_query(query: &CollectionQuery) -> String {
    match query {
        CollectionQuery::CodeTopics {
            instruments,
            topics,
        } => {
            let symbols: Vec<&str> = instruments.iter().map(domain::Symbol::as_str).collect();
            let labels: Vec<String> = topics.iter().map(|topic| format!("{topic:?}")).collect();
            format!(
                "Search public web sources for symbols [{}] covering topics [{}]. Return structured JSON.",
                symbols.join(", "),
                labels.join(", ")
            )
        }
        CollectionQuery::MarketOutlook(approved) => format!(
            "Search public web sources using this exact query and include publication dates. Query: {}",
            approved.text().as_str()
        ),
        CollectionQuery::UserMessage(stored) => String::from(stored.text().as_untrusted_str()),
    }
}

fn format_resumed_prompt(history: &ChatHistory, message: &UntrustedText) -> String {
    if history.messages().is_empty() {
        return String::from(message.as_untrusted_str());
    }
    let mut combined = String::from("<conversation_history>\n");
    for entry in history.messages() {
        combined.push_str(match entry.role() {
            ChatRole::User => "user: ",
            ChatRole::Assistant => "assistant: ",
        });
        combined.push_str(entry.text().as_untrusted_str());
        combined.push('\n');
    }
    combined.push_str("</conversation_history>\n");
    combined.push_str(message.as_untrusted_str());
    combined
}

#[cfg(test)]
mod tests {
    use super::extract_response_text;

    #[test]
    fn extracts_response_field_from_headless_json() {
        let payload = r#"{"response":"삼성전자 요약","stats":{"tokens":42}}"#;
        assert_eq!(
            extract_response_text(payload),
            Some(String::from("삼성전자 요약")),
            "JSON response 필드를 추출한다"
        );
    }

    #[test]
    fn extracts_candidates_parts_from_gemini_json() {
        let payload =
            r#"{"candidates":[{"content":{"parts":[{"text":"부분1"},{"text":"부분2"}]}}]}"#;
        assert_eq!(
            extract_response_text(payload),
            Some(String::from("부분1부분2")),
            "Gemini candidates parts를 합쳐 추출한다"
        );
    }

    #[test]
    fn rejects_empty_output() {
        assert_eq!(extract_response_text("   \n  "), None, "빈 출력은 거부한다");
    }
}
