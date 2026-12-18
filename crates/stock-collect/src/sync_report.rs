use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use application::{LoadReport, PreparedTables, RowCount, SinkTarget, TableCounts};
use notion_sink::ViewCounts;
use serde::{Deserialize, Serialize};

use crate::account_guard::{AccountNumbers, Mention, Origin, Shape};
use crate::exit::CollectExit;
use crate::write_line;

pub(crate) const REPORT_VERSION: u32 = 1;

pub(crate) const REDACTED_TEXT: &str = "가림: 계좌번호로 보이는 숫자가 있어 지움";

const REPORT_FILE: &str = "last_sync.json";

#[must_use]
pub(crate) fn default_report_path(home: &Path) -> PathBuf {
    home.join(".local")
        .join("state")
        .join("stock-collect")
        .join(REPORT_FILE)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExitEntry {
    code: u8,
    name: String,
    meaning: String,
}

impl From<CollectExit> for ExitEntry {
    fn from(exit: CollectExit) -> Self {
        Self {
            code: exit.status().as_u8(),
            name: exit.name().to_owned(),
            meaning: exit.meaning().to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoteEntry {
    pub(crate) label: String,
    pub(crate) count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceEntry {
    pub(crate) source: String,
    pub(crate) line: String,
    pub(crate) added: Option<usize>,
    pub(crate) received: Option<usize>,
    pub(crate) skipped: usize,
    pub(crate) notes: Vec<NoteEntry>,
    pub(crate) failures: Vec<String>,
    pub(crate) remarks: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StageState {
    Ran,
    SkippedAccountCheck,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TossEntry {
    exit: ExitEntry,
    sources: Vec<SourceEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FeedsEntry {
    state: StageState,
    exit: ExitEntry,
    sources: Vec<SourceEntry>,
    repairs: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TablesPrepared {
    created: usize,
    existing: usize,
    renamed: usize,
    added: usize,
}

impl From<&PreparedTables> for TablesPrepared {
    fn from(tables: &PreparedTables) -> Self {
        Self {
            created: count(tables.created),
            existing: count(tables.existing),
            renamed: count(tables.renamed),
            added: count(tables.added),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PrepareEntry {
    exit: ExitEntry,
    tables: Option<TablesPrepared>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TableEntry {
    table: String,
    added: usize,
    updated: usize,
    skipped: usize,
    failed: usize,
    archived: usize,
    deduplicated: usize,
}

impl TableEntry {
    fn of(table: String, counts: &TableCounts) -> Self {
        Self {
            table,
            added: count(counts.added),
            updated: count(counts.updated),
            skipped: count(counts.skipped),
            failed: count(counts.failed),
            archived: count(counts.archived),
            deduplicated: count(counts.deduplicated),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileCount {
    pub(crate) file: String,
    pub(crate) count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LoadEntry {
    exit: ExitEntry,
    tables: Vec<TableEntry>,
    total: Option<TableEntry>,
    unreadable: Vec<FileCount>,
    held_back_account_match: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BlockState {
    Refreshed,
    HeldAccountMatch,
    HeldUnshaped,
    HeldTooLarge,
    Failed,
    PageUnprepared,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ViewsEntry {
    created: usize,
    updated: usize,
    removed: usize,
}

impl From<&ViewCounts> for ViewsEntry {
    fn from(counts: &ViewCounts) -> Self {
        Self {
            created: count(counts.created),
            updated: count(counts.updated),
            removed: count(counts.removed),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DashboardEntry {
    pub(crate) line: String,
    pub(crate) block: BlockState,
    pub(crate) views: Option<ViewsEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NotionEntry {
    state: StageState,
    prepare: Option<PrepareEntry>,
    load: Option<LoadEntry>,
    dashboard: Option<DashboardEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReportTarget {
    Data,
    Test,
}

impl From<SinkTarget> for ReportTarget {
    fn from(target: SinkTarget) -> Self {
        match target {
            SinkTarget::Data => Self::Data,
            SinkTarget::Test => Self::Test,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AccountCheck {
    Checked,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SyncReport {
    version: u32,
    target: ReportTarget,
    started_at: Option<String>,
    finished_at: Option<String>,
    exit: ExitEntry,
    toss: TossEntry,
    feeds: FeedsEntry,
    notion: NotionEntry,
    failure_reasons: Vec<String>,
    account_check: AccountCheck,
    redacted: usize,
}

const fn free(text: &mut String) -> (Shape, &mut String) {
    (Shape::Free, text)
}

const fn count(value: RowCount) -> usize {
    *value.as_usize()
}

#[derive(Debug)]
pub(crate) struct LoadParts {
    pub(crate) report: Option<LoadReport>,
    pub(crate) unreadable: Vec<FileCount>,
    pub(crate) held_back: usize,
}

#[must_use]
pub(crate) fn load_entry(exit: CollectExit, parts: LoadParts) -> LoadEntry {
    let (tables, total) = parts.report.map_or_else(
        || (Vec::new(), None),
        |report| {
            let total = TableEntry::of(String::from("합계"), &report.totals());
            (
                report
                    .tables
                    .iter()
                    .map(|row| TableEntry::of(row.table.to_string(), &row.counts))
                    .collect(),
                Some(total),
            )
        },
    );
    LoadEntry {
        exit: exit.into(),
        tables,
        total,
        unreadable: parts.unreadable,
        held_back_account_match: parts.held_back,
    }
}

#[derive(Debug)]
pub(crate) struct FeedsParts {
    pub(crate) state: StageState,
    pub(crate) exit: CollectExit,
    pub(crate) sources: Vec<SourceEntry>,
    pub(crate) repairs: usize,
}

#[derive(Debug)]
pub(crate) struct NotionParts {
    pub(crate) state: StageState,
    pub(crate) prepare: Option<(CollectExit, Option<TablesPrepared>)>,
    pub(crate) load: Option<LoadEntry>,
    pub(crate) dashboard: Option<DashboardEntry>,
}

#[derive(Debug)]
pub(crate) struct SyncParts {
    pub(crate) target: SinkTarget,
    pub(crate) times: (Option<String>, Option<String>),
    pub(crate) exit: CollectExit,
    pub(crate) toss: (CollectExit, Vec<SourceEntry>),
    pub(crate) feeds: FeedsParts,
    pub(crate) notion: NotionParts,
    pub(crate) failure_reasons: Vec<String>,
}

impl SyncReport {
    pub(crate) fn assemble(parts: SyncParts, guard: Option<&AccountNumbers>) -> Self {
        let report = Self {
            version: REPORT_VERSION,
            target: parts.target.into(),
            started_at: parts.times.0,
            finished_at: parts.times.1,
            exit: parts.exit.into(),
            toss: TossEntry {
                exit: parts.toss.0.into(),
                sources: parts.toss.1,
            },
            feeds: FeedsEntry {
                state: parts.feeds.state,
                exit: parts.feeds.exit.into(),
                sources: parts.feeds.sources,
                repairs: parts.feeds.repairs,
            },
            notion: NotionEntry {
                state: parts.notion.state,
                prepare: parts.notion.prepare.map(|(exit, tables)| PrepareEntry {
                    exit: exit.into(),
                    tables,
                }),
                load: parts.notion.load,
                dashboard: parts.notion.dashboard,
            },
            failure_reasons: parts.failure_reasons,
            account_check: match guard {
                Some(_) => AccountCheck::Checked,
                None => AccountCheck::Unavailable,
            },
            redacted: 0,
        };
        match guard {
            Some(numbers) => report.screened(numbers),
            None => report,
        }
    }

    fn screened(mut self, numbers: &AccountNumbers) -> Self {
        let mut redacted = 0_usize;
        for (shape, text) in self.texts_mut() {
            match numbers.mentions(text, Origin::Toss, shape) {
                Mention::Found => {
                    REDACTED_TEXT.clone_into(text);
                    redacted = redacted.saturating_add(1);
                }
                Mention::Clear => {}
            }
        }
        self.redacted = redacted;
        self
    }

    fn texts_mut(&mut self) -> Vec<(Shape, &mut String)> {
        let mut texts: Vec<(Shape, &mut String)> = Vec::new();
        for time in self
            .started_at
            .iter_mut()
            .chain(self.finished_at.iter_mut())
        {
            texts.push((Shape::Structured, time));
        }
        let mut exits: Vec<&mut ExitEntry> =
            vec![&mut self.exit, &mut self.toss.exit, &mut self.feeds.exit];
        if let Some(prepare) = self.notion.prepare.as_mut() {
            exits.push(&mut prepare.exit);
        }
        let mut tables: Vec<&mut TableEntry> = Vec::new();
        let mut files: Vec<&mut FileCount> = Vec::new();
        if let Some(load) = self.notion.load.as_mut() {
            exits.push(&mut load.exit);
            tables.extend(load.tables.iter_mut());
            tables.extend(load.total.iter_mut());
            files.extend(load.unreadable.iter_mut());
        }
        for exit in exits {
            texts.push(free(&mut exit.name));
            texts.push(free(&mut exit.meaning));
        }
        for source in self
            .toss
            .sources
            .iter_mut()
            .chain(self.feeds.sources.iter_mut())
        {
            texts.push(free(&mut source.source));
            texts.push(free(&mut source.line));
            texts.extend(source.notes.iter_mut().map(|note| free(&mut note.label)));
            texts.extend(source.failures.iter_mut().map(free));
            texts.extend(source.remarks.iter_mut().map(free));
        }
        texts.extend(tables.into_iter().map(|table| free(&mut table.table)));
        texts.extend(files.into_iter().map(|file| free(&mut file.file)));
        if let Some(dashboard) = self.notion.dashboard.as_mut() {
            texts.push(free(&mut dashboard.line));
        }
        texts.extend(self.failure_reasons.iter_mut().map(free));
        texts
    }
}

#[derive(Debug)]
pub(crate) struct Recorded<'inner, W: Write> {
    inner: &'inner mut W,
    copy: Vec<u8>,
}

impl<'inner, W: Write> Recorded<'inner, W> {
    pub(crate) const fn new(inner: &'inner mut W) -> Self {
        Self {
            inner,
            copy: Vec::new(),
        }
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        String::from_utf8_lossy(&self.copy)
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned)
            .collect()
    }
}

impl<W: Write> Write for Recorded<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(buf)?;
        if let Some(part) = buf.get(..written) {
            self.copy.extend_from_slice(part);
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn temp_path(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!(".{name}.{}.writing", std::process::id())))
}

fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temp = temp_path(path).ok_or_else(|| std::io::Error::from(ErrorKind::InvalidInput))?;
    let written = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| {
            let mut file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&temp)?;
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temp, path));
    if written.is_err() {
        match fs::remove_file(&temp) {
            Ok(()) | Err(_) => {}
        }
    }
    written
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Discarded {
    Cleared,
    Announced,
}

pub(crate) fn discard_previous(path: Option<&Path>) -> Discarded {
    let Some(found) = path else {
        return Discarded::Cleared;
    };
    match fs::remove_file(found) {
        Err(failure) if failure.kind() != ErrorKind::NotFound => Discarded::Announced,
        Ok(()) | Err(_) => Discarded::Cleared,
    }
}

const WRITE_FAILED: &str =
    "실행 보고(last_sync.json)를 쓰지 못했습니다. 종료 코드와 위 출력은 그대로입니다.";

fn encode_and_write(path: &Path, report: &SyncReport) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(report)?;
    bytes.push(b'\n');
    write_atomically(path, &bytes)
}

pub(crate) fn deliver<Err: Write>(
    path: Option<&Path>,
    report: &SyncReport,
    discarded: Discarded,
    err: &mut Err,
) {
    let written = path.map_or_else(
        || Err(std::io::Error::from(ErrorKind::NotFound)),
        |found| encode_and_write(found, report),
    );
    match (written, discarded) {
        (Err(_), Discarded::Cleared | Discarded::Announced) | (Ok(()), Discarded::Announced) => {
            write_line(err, WRITE_FAILED);
        }
        (Ok(()), Discarded::Cleared) => {}
    }
}

pub(crate) fn show_report<Out: Write, Err: Write>(
    path: Option<&Path>,
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    let Some(found) = path else {
        write_line(
            err,
            "홈 폴더를 알 수 없어 실행 보고 위치를 정하지 못했습니다. --report <경로>를 주세요.",
        );
        return CollectExit::RuntimeUnavailable;
    };
    let bytes = match fs::read(found) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            write_line(
                err,
                "마지막 실행 보고가 없습니다. sync가 아직 끝까지 돌지 않았거나 보고를 쓰지 못했습니다.",
            );
            return CollectExit::ReportMissing;
        }
        Err(_error) => {
            write_line(err, "실행 보고 파일을 읽지 못했습니다.");
            return CollectExit::InputInvalid;
        }
    };
    let parsed = serde_json::from_slice::<SyncReport>(&bytes)
        .ok()
        .filter(|report| report.version == REPORT_VERSION);
    let Some(report) = parsed else {
        write_line(
            err,
            "실행 보고 파일의 형식이 틀렸습니다. sync를 다시 실행하면 새로 씁니다.",
        );
        return CollectExit::InputInvalid;
    };
    match serde_json::to_string_pretty(&report) {
        Ok(text) if writeln!(out, "{text}").is_ok() => CollectExit::Success,
        Ok(_) | Err(_) => {
            write_line(err, "표준 출력에 실행 보고를 기록하지 못했습니다.");
            CollectExit::OutputFailed
        }
    }
}

#[cfg(test)]
mod tests {
    use application::SinkTarget;

    use std::io::Write;
    use std::path::Path;

    use super::{Discarded, discard_previous};
    use super::{
        FeedsParts, NotionParts, REDACTED_TEXT, Recorded, SourceEntry, StageState, SyncParts,
        SyncReport, deliver, show_report,
    };
    use crate::account_guard::AccountNumbers;
    use crate::exit::CollectExit;

    const ACCOUNT: &str = "98765437731";

    fn source(name: &str, line: &str, failure: &str) -> SourceEntry {
        SourceEntry {
            source: name.to_owned(),
            line: line.to_owned(),
            added: Some(1),
            received: None,
            skipped: 0,
            notes: Vec::new(),
            failures: vec![failure.to_owned()],
            remarks: Vec::new(),
        }
    }

    fn parts(reasons: Vec<String>) -> SyncParts {
        SyncParts {
            target: SinkTarget::Test,
            times: (
                Some(String::from("2026-12-18T09:00:00+09:00")),
                Some(String::from("2026-12-18T09:01:00+09:00")),
            ),
            exit: CollectExit::LoadPartiallyFailed,
            toss: (
                CollectExit::LoadPartiallyFailed,
                vec![source(
                    "보유 종목",
                    "보유 종목: 새 항목 1, 건너뜀 0, 실패 계좌 987-65-437731",
                    "서버 오류",
                )],
            ),
            feeds: FeedsParts {
                state: StageState::Ran,
                exit: CollectExit::Success,
                sources: vec![source("Hankyung", "Hankyung: 새 항목 1", "끝 37731")],
                repairs: 0,
            },
            notion: NotionParts {
                state: StageState::Ran,
                prepare: None,
                load: None,
                dashboard: None,
            },
            failure_reasons: reasons,
        }
    }

    #[test]
    fn account_numbers_mixed_into_reasons_are_replaced_and_counted() {
        let guard = AccountNumbers::from_numbers([ACCOUNT]).expect("guard");
        let reasons = vec![
            String::from("토스 계좌 98765437731 조회가 실패했습니다."),
            String::from("메모 ９８７ㅡ６５ㅡ４３７７３１ 확인"),
            String::from("노션 요청이 실패했습니다."),
        ];
        let report = SyncReport::assemble(parts(reasons), Some(&guard));
        let text = serde_json::to_string(&report).expect("json");
        for needle in ["437731", "987654", "37731", "987-65", "４３７７３１"] {
            assert!(!text.contains(needle), "{needle} in {text}");
        }
        assert_eq!(report.redacted, 4);
        assert_eq!(
            report.failure_reasons,
            vec![
                REDACTED_TEXT.to_owned(),
                REDACTED_TEXT.to_owned(),
                String::from("노션 요청이 실패했습니다."),
            ]
        );
        assert_eq!(
            report.started_at.as_deref(),
            Some("2026-12-18T09:00:00+09:00")
        );
    }

    #[test]
    fn a_report_without_a_guard_is_marked_unchecked_and_left_as_is() {
        let reasons = vec![String::from("토스 계좌 98765437731 조회가 실패했습니다.")];
        let report = SyncReport::assemble(parts(reasons.clone()), None);
        assert_eq!(report.redacted, 0);
        assert_eq!(report.failure_reasons, reasons);
        let text = serde_json::to_string(&report).expect("json");
        assert!(text.contains("\"account_check\":\"unavailable\""), "{text}");
    }

    struct Refusing;

    impl Write for Refusing {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("closed"))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("closed"))
        }
    }

    #[test]
    fn recorded_copies_what_it_passes_on_and_skips_blank_lines() {
        let mut inner = Vec::new();
        let mut recorded = Recorded::new(&mut inner);
        writeln!(recorded, "첫 줄").expect("write");
        writeln!(recorded, "  ").expect("write");
        writeln!(recorded, "둘째 줄").expect("write");
        recorded.flush().expect("flush");
        assert_eq!(recorded.lines(), vec!["첫 줄", "둘째 줄"]);
        assert_eq!(
            String::from_utf8(inner).expect("utf8"),
            "첫 줄\n  \n둘째 줄\n"
        );
        let mut refusing = Refusing;
        let mut closed = Recorded::new(&mut refusing);
        assert!(writeln!(closed, "x").is_err());
        assert!(closed.flush().is_err());
        assert_eq!(closed.lines(), Vec::<String>::new());
    }

    #[test]
    fn a_report_without_a_place_or_name_is_announced_once() {
        let report = SyncReport::assemble(parts(Vec::new()), None);
        for path in [None, Some(Path::new("/"))] {
            let mut err = Vec::new();
            deliver(path, &report, Discarded::Cleared, &mut err);
            let text = String::from_utf8(err).expect("utf8");
            assert_eq!(text.lines().count(), 1, "{path:?}");
            assert!(text.starts_with("실행 보고(last_sync.json)를 쓰지 못했습니다."));
            let mut again = Vec::new();
            deliver(path, &report, Discarded::Announced, &mut again);
            assert_eq!(
                String::from_utf8(again).expect("utf8").lines().count(),
                1,
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_previous_report_that_cannot_be_removed_is_announced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = testkit::canonical_temp_dir()
            .expect("temp")
            .join(format!("stock-collect-discard-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("last_sync.json");
        assert_eq!(discard_previous(Some(&path)), Discarded::Cleared);
        assert_eq!(discard_previous(None), Discarded::Cleared);
        std::fs::write(&path, "PREVIOUS-RUN").expect("previous");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).expect("lock");
        let locked = discard_previous(Some(&path));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("unlock");
        assert_eq!(locked, Discarded::Announced);
        assert_eq!(discard_previous(Some(&path)), Discarded::Cleared);
        assert!(!path.exists());
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn report_output_failures_exit_four() {
        let dir = testkit::canonical_temp_dir()
            .expect("temp")
            .join(format!("stock-collect-report-unit-{}", std::process::id()));
        let path = dir.join("last_sync.json");
        let report = SyncReport::assemble(parts(Vec::new()), None);
        let mut err = Vec::new();
        deliver(Some(&path), &report, Discarded::Cleared, &mut err);
        assert_eq!(err.len(), 0);
        let mut shown_err = Vec::new();
        let exit = show_report(Some(&path), &mut Refusing, &mut shown_err);
        assert_eq!(exit, CollectExit::OutputFailed);
        assert_eq!(
            String::from_utf8(shown_err).expect("utf8").lines().count(),
            1
        );
        match std::fs::remove_dir_all(&dir) {
            Ok(()) | Err(_) => {}
        }
    }
}
