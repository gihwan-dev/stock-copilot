use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::Path;

use crate::git_base;
use crate::test_diff::approval::{valid_hash, valid_path, valid_task};

pub(super) const BUNDLES_DIR: &str = "harness/test-diff/bundles";
pub(super) const DRAFT_REASON: &str = "승인 사유를 적는다";
pub(super) const RETIRE_DRAFT_REASON: &str = "은퇴 사유를 적는다";
pub(super) const RETIRE_DRAFT_SYMBOL: &str = "제품 심볼을 적는다";
pub(super) const RETIRED_PREFIX: &str = "test-diff:removed:";
pub(super) const RETIRED_SUPPORT_PREFIX: &str = "test-diff:support-removed:";
pub(super) const DELETED_AFTER: &str = "deleted";
const RETIRE_KEY: &str = "retire";
const RETIRE_SUPPORT_KEY: &str = "retire_support";
const RETIRE_KEYS: [&str; 3] = ["finding", "symbols", "reason"];
pub(super) const CONFIRM_KEY: &str = "confirm";
const PLACEHOLDER_REASONS: [&str; 9] = [
    DRAFT_REASON,
    RETIRE_DRAFT_REASON,
    "todo",
    "tbd",
    "fixme",
    "-",
    "...",
    "사유",
    "삭제",
];
const MINIMUM_REASON_CHARACTERS: usize = 10;
const PLACEHOLDER_WORDS: [&str; 4] = ["todo", "tbd", "fixme", "xxx"];

const BASE_KEYS: [&str; 5] = ["task", "base_commit", "reason", "findings", "file"];
const TARGET_KEYS: [&str; 3] = ["merge_head", "target_commit", "target_tree"];
const FILE_KEYS: [&str; 3] = ["path", "before_sha256", "after_sha256"];
const APPROVABLE_PREFIXES: [&str; 2] = ["test-diff:modified:", "test-diff:support-modified:"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    MergeHead(String),
    Commit(String),
    Tree(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FileEntry {
    pub(super) path: String,
    pub(super) before: String,
    pub(super) after: AfterState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AfterState {
    Present(String),
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Symbol {
    pub(super) path: String,
    pub(super) name: String,
}

impl Symbol {
    pub(super) fn label(&self) -> String {
        format!("{}::{}", self.path, self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SymbolEntry {
    Exact(Symbol),
    Placeholder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RetireEntry {
    pub(super) finding: String,
    pub(super) subject: String,
    pub(super) symbols: Vec<SymbolEntry>,
    pub(super) reason: String,
    pub(super) confirm: Confirmation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Confirmation {
    Absent,
    Listed(BTreeSet<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Bundle {
    pub(super) task: String,
    pub(super) base_commit: String,
    pub(super) target: Target,
    pub(super) reason: String,
    pub(super) findings: BTreeSet<String>,
    pub(super) files: BTreeMap<String, FileEntry>,
    pub(super) retire: BTreeMap<String, RetireEntry>,
    pub(super) retire_support: BTreeMap<String, RetireEntry>,
}

#[derive(Debug, Clone, Copy)]
struct RetireSection {
    key: &'static str,
    prefix: &'static str,
    subject: &'static str,
    optional: &'static [&'static str],
}

const TEST_SECTION: RetireSection = RetireSection {
    key: RETIRE_KEY,
    prefix: RETIRED_PREFIX,
    subject: "테스트 ID",
    optional: &[CONFIRM_KEY],
};

const SUPPORT_SECTION: RetireSection = RetireSection {
    key: RETIRE_SUPPORT_KEY,
    prefix: RETIRED_SUPPORT_PREFIX,
    subject: "지원 코드 ID",
    optional: &[],
};

impl Bundle {
    pub(super) fn approved_findings(&self) -> BTreeSet<String> {
        self.findings
            .iter()
            .chain(self.retire.keys())
            .chain(self.retire_support.keys())
            .cloned()
            .collect()
    }

    pub(super) fn approved_count(&self) -> usize {
        self.findings
            .len()
            .saturating_add(self.retire.len())
            .saturating_add(self.retire_support.len())
    }
}

fn require_text<'a>(table: &'a toml::Table, label: &str, key: &str) -> Result<&'a str, String> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("{label}: {key}가 없다"))
}

fn valid_finding_text(finding: &str) -> bool {
    APPROVABLE_PREFIXES.iter().any(|prefix| {
        finding
            .strip_prefix(prefix)
            .is_some_and(|rest| !rest.trim().is_empty())
    }) && !finding.contains('*')
        && !finding.contains('\n')
        && !finding.contains('\r')
}

fn parse_target(table: &toml::Table, label: &str, base_commit: &str) -> Result<Target, String> {
    let present: Vec<&str> = TARGET_KEYS
        .into_iter()
        .filter(|key| table.contains_key(*key))
        .collect();
    let [selected] = present.as_slice() else {
        return Err(format!(
            "{label}: merge_head, target_commit, target_tree 중 정확히 하나만 있어야 한다"
        ));
    };
    let value = require_text(table, label, selected)?;
    if !git_base::is_commit_id(value) {
        return Err(format!(
            "{label}: {selected}는 40자리 소문자 16진수여야 한다"
        ));
    }
    match *selected {
        "merge_head" => {
            if value == base_commit {
                return Err(format!("{label}: merge_head는 base_commit과 달라야 한다"));
            }
            Ok(Target::MergeHead(String::from(value)))
        }
        "target_commit" => {
            if value == base_commit {
                return Err(format!(
                    "{label}: target_commit은 base_commit과 달라야 한다"
                ));
            }
            Ok(Target::Commit(String::from(value)))
        }
        "target_tree" => Ok(Target::Tree(String::from(value))),
        _ => Err(format!("{label}: 알 수 없는 대상 키다: {selected}")),
    }
}

fn parse_findings(
    table: &toml::Table,
    label: &str,
    retiring: usize,
) -> Result<BTreeSet<String>, String> {
    let entries = table
        .get("findings")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!("{label}: findings 배열이 없다"))?;
    if entries.is_empty() && retiring == 0 {
        return Err(format!("{label}: findings가 비어 있다"));
    }
    let mut result = BTreeSet::new();
    for entry in entries {
        let text = entry
            .as_str()
            .ok_or_else(|| format!("{label}: findings 항목은 문자열이어야 한다"))?;
        if !valid_finding_text(text) {
            return Err(format!(
                "{label}: 승인할 수 없거나 형식이 잘못된 지적이다: {text}"
            ));
        }
        if !result.insert(String::from(text)) {
            return Err(format!("{label}: 중복 지적이다: {text}"));
        }
    }
    Ok(result)
}

fn parse_files(table: &toml::Table, label: &str) -> Result<BTreeMap<String, FileEntry>, String> {
    let entries = table
        .get("file")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!("{label}: file 목록이 없다"))?;
    if entries.is_empty() {
        return Err(format!("{label}: file 목록이 비어 있다"));
    }
    let mut files = BTreeMap::new();
    for entry in entries {
        let row = entry
            .as_table()
            .ok_or_else(|| format!("{label}: file 항목이 표가 아니다"))?;
        if FILE_KEYS.iter().any(|key| !row.contains_key(*key))
            || row.keys().any(|key| !FILE_KEYS.contains(&key.as_str()))
        {
            return Err(format!("{label}: file 필드가 다르다"));
        }
        let path = require_text(row, label, "path")?;
        let before = require_text(row, label, "before_sha256")?;
        let after_text = require_text(row, label, "after_sha256")?;
        let after = if after_text == DELETED_AFTER {
            AfterState::Deleted
        } else {
            AfterState::Present(String::from(after_text))
        };
        let after_valid = match &after {
            AfterState::Present(hash) => valid_hash(hash) && hash != before,
            AfterState::Deleted => true,
        };
        if !valid_path(path) || path.starts_with("harness/") || !valid_hash(before) || !after_valid
        {
            return Err(format!("{label}: file 값이 잘못됐다: {path}"));
        }
        let item = FileEntry {
            path: String::from(path),
            before: String::from(before),
            after,
        };
        if files.insert(String::from(path), item).is_some() {
            return Err(format!("{label}: 중복 파일 항목이다: {path}"));
        }
    }
    Ok(files)
}

pub(super) fn placeholder_reason(reason: &str) -> bool {
    let trimmed = reason.trim();
    PLACEHOLDER_REASONS
        .iter()
        .any(|placeholder| trimmed.eq_ignore_ascii_case(placeholder))
        || PLACEHOLDER_WORDS
            .iter()
            .any(|word| starts_with_word(trimmed, word))
        || trimmed.chars().count() < MINIMUM_REASON_CHARACTERS
}

fn starts_with_word(text: &str, word: &str) -> bool {
    text.get(..word.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(word))
        && text
            .get(word.len()..)
            .and_then(|rest| rest.chars().next())
            .is_none_or(|next| !next.is_ascii_alphanumeric() && next != '_')
}

fn valid_identifier(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|next| next.is_ascii_alphanumeric() || next == '_')
        && name != "_"
        && !["self", "super", "crate", "Self"].contains(&name)
}

fn parse_symbol(label: &str, text: &str) -> Result<SymbolEntry, String> {
    if text.trim() == RETIRE_DRAFT_SYMBOL {
        return Err(format!(
            "{label}: 초안 자리표시 심볼(\"{RETIRE_DRAFT_SYMBOL}\")을 실제 제품 심볼(<경로>.rs::<이름>)로 바꿔야 한다"
        ));
    }
    let (path, raw_name) = text
        .rsplit_once("::")
        .ok_or_else(|| format!("{label}: 심볼은 <경로>.rs::<이름> 형식이어야 한다: {text}"))?;
    let name = crate::rust_names::normalize(raw_name);
    if !valid_path(path)
        || path.starts_with("harness/")
        || !crate::test_diff::in_scope(path)
        || !valid_identifier(&name)
    {
        return Err(format!(
            "{label}: 심볼은 <경로>.rs::<이름> 형식이어야 한다: {text}"
        ));
    }
    Ok(SymbolEntry::Exact(Symbol {
        path: String::from(path),
        name,
    }))
}

fn parse_confirm(label: &str, row: &toml::Table, key: &str) -> Result<Confirmation, String> {
    let Some(value) = row.get(CONFIRM_KEY) else {
        return Ok(Confirmation::Absent);
    };
    let lines = value
        .as_array()
        .ok_or_else(|| format!("{label}: {key} {CONFIRM_KEY}는 문자열 배열이어야 한다"))?;
    let mut listed = BTreeSet::new();
    for line in lines {
        let text = line
            .as_str()
            .ok_or_else(|| format!("{label}: {key} {CONFIRM_KEY} 항목은 문자열이어야 한다"))?;
        if !listed.insert(String::from(text)) {
            return Err(format!("{label}: 중복 {CONFIRM_KEY} 항목이다: {text}"));
        }
    }
    Ok(Confirmation::Listed(listed))
}

fn parse_retire_row(
    label: &str,
    row: &toml::Table,
    section: RetireSection,
) -> Result<RetireEntry, String> {
    let key = section.key;
    if RETIRE_KEYS.iter().any(|field| !row.contains_key(*field))
        || row.keys().any(|field| {
            !RETIRE_KEYS.contains(&field.as_str()) && !section.optional.contains(&field.as_str())
        })
    {
        return Err(format!("{label}: {key} 필드가 다르다"));
    }
    let finding = require_text(row, label, "finding")?;
    let subject = finding
        .strip_prefix(section.prefix)
        .filter(|rest| !rest.trim().is_empty() && rest.trim() == *rest)
        .filter(|_| !finding.contains('*') && !finding.contains('\n') && !finding.contains('\r'))
        .ok_or_else(|| {
            format!(
                "{label}: {key} finding은 {}<{}> 한 건이어야 한다: {finding}",
                section.prefix, section.subject
            )
        })?;
    let reason = require_text(row, label, "reason")?;
    if placeholder_reason(reason) {
        return Err(format!(
            "{label}: {key} 사유가 자리표시이거나 너무 짧다: {finding}"
        ));
    }
    let entries = row
        .get("symbols")
        .and_then(toml::Value::as_array)
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| format!("{label}: {key} symbols가 비어 있다: {finding}"))?;
    let mut symbols = Vec::new();
    for entry in entries {
        let text = entry
            .as_str()
            .ok_or_else(|| format!("{label}: {key} symbols 항목은 문자열이어야 한다"))?;
        let symbol = parse_symbol(label, text)?;
        if symbols.contains(&symbol) {
            return Err(format!("{label}: 중복 심볼이다: {text}"));
        }
        symbols.push(symbol);
    }
    let confirm = parse_confirm(label, row, key)?;
    Ok(RetireEntry {
        finding: String::from(finding),
        subject: String::from(subject),
        symbols,
        reason: String::from(reason),
        confirm,
    })
}

fn parse_retire(
    table: &toml::Table,
    label: &str,
    section: RetireSection,
) -> Result<BTreeMap<String, RetireEntry>, String> {
    let key = section.key;
    let Some(value) = table.get(key) else {
        return Ok(BTreeMap::new());
    };
    let entries = value
        .as_array()
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| format!("{label}: {key} 목록이 비어 있거나 표 배열이 아니다"))?;
    let mut result = BTreeMap::new();
    for entry in entries {
        let row = entry
            .as_table()
            .ok_or_else(|| format!("{label}: {key} 항목이 표가 아니다"))?;
        let parsed = parse_retire_row(label, row, section)?;
        if result.contains_key(&parsed.finding) {
            return Err(format!("{label}: 중복 {key} 항목이다: {}", parsed.finding));
        }
        result.insert(parsed.finding.clone(), parsed);
    }
    Ok(result)
}

pub(super) fn valid_bundle_relative_path(path: &str) -> bool {
    path.strip_prefix(&format!("{BUNDLES_DIR}/"))
        .and_then(|rest| rest.strip_suffix(".toml"))
        .is_some_and(|stem| !stem.contains('/') && valid_task(stem))
}

fn expected_task_from_path(path: &str) -> Option<&str> {
    Path::new(path)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .and_then(|name| name.strip_suffix(".toml"))
        .filter(|stem| valid_task(stem))
}

type Approvals = (
    BTreeMap<String, RetireEntry>,
    BTreeMap<String, RetireEntry>,
    BTreeSet<String>,
);

fn parse_approvals(table: &toml::Table, label: &str) -> Result<Approvals, String> {
    let retire = parse_retire(table, label, TEST_SECTION)?;
    let retire_support = parse_retire(table, label, SUPPORT_SECTION)?;
    let findings = parse_findings(
        table,
        label,
        retire.len().saturating_add(retire_support.len()),
    )?;
    if let Some(overlap) = findings
        .iter()
        .find(|finding| retire.contains_key(*finding) || retire_support.contains_key(*finding))
    {
        return Err(format!(
            "{label}: findings와 retire에 같은 지적이 있다: {overlap}"
        ));
    }
    Ok((retire, retire_support, findings))
}

pub(super) fn parse(label: &str, contents: &str) -> Result<Bundle, String> {
    let table: toml::Table = contents
        .parse()
        .map_err(|error: toml::de::Error| format!("{label}: {error}"))?;
    if BASE_KEYS.iter().any(|key| !table.contains_key(*key))
        || table.keys().any(|key| {
            !BASE_KEYS.contains(&key.as_str())
                && !TARGET_KEYS.contains(&key.as_str())
                && key != RETIRE_KEY
                && key != RETIRE_SUPPORT_KEY
        })
    {
        return Err(format!("{label}: 묶음 필드가 다르다"));
    }
    let task = require_text(&table, label, "task")?;
    if !valid_task(task) {
        return Err(format!("{label}: task 형식이 잘못됐다: {task}"));
    }
    if let Some(stem) = expected_task_from_path(label)
        && stem != task
    {
        return Err(format!(
            "{label}: 파일 이름({stem}.toml)과 task({task})가 다르다"
        ));
    }
    let base_commit = require_text(&table, label, "base_commit")?;
    if !git_base::is_commit_id(base_commit) {
        return Err(format!(
            "{label}: base_commit은 40자리 소문자 16진수여야 한다"
        ));
    }
    let target = parse_target(&table, label, base_commit)?;
    let reason = require_text(&table, label, "reason")?;
    if reason.trim() == DRAFT_REASON {
        return Err(format!(
            "{label}: 초안 기본 reason(\"{DRAFT_REASON}\")을 실제 승인 사유로 바꿔야 한다"
        ));
    }
    let (retire, retire_support, findings) = parse_approvals(&table, label)?;
    let files = parse_files(&table, label)?;
    Ok(Bundle {
        task: String::from(task),
        base_commit: String::from(base_commit),
        target,
        reason: String::from(reason),
        findings,
        files,
        retire,
        retire_support,
    })
}

fn quote_toml(value: &str) -> String {
    toml::Value::String(String::from(value)).to_string()
}

fn render_retire(output: &mut String, key: &str, entry: &RetireEntry) -> std::fmt::Result {
    writeln!(output, "\n[[{key}]]")?;
    writeln!(output, "finding = {}", quote_toml(&entry.finding))?;
    writeln!(output, "symbols = [")?;
    for symbol in &entry.symbols {
        let text = match symbol {
            SymbolEntry::Exact(exact) => exact.label(),
            SymbolEntry::Placeholder => String::from(RETIRE_DRAFT_SYMBOL),
        };
        writeln!(output, "  {},", quote_toml(&text))?;
    }
    writeln!(output, "]")?;
    writeln!(output, "reason = {}", quote_toml(&entry.reason))?;
    if let Confirmation::Listed(lines) = &entry.confirm {
        writeln!(output, "{CONFIRM_KEY} = [")?;
        for line in lines {
            writeln!(output, "  {},", quote_toml(line))?;
        }
        writeln!(output, "]")?;
    }
    Ok(())
}

pub(super) fn render(bundle: &Bundle) -> Result<String, String> {
    let mut output = String::new();
    let (target_key, target_value) = match &bundle.target {
        Target::MergeHead(sha) => ("merge_head", sha.as_str()),
        Target::Commit(sha) => ("target_commit", sha.as_str()),
        Target::Tree(sha) => ("target_tree", sha.as_str()),
    };
    writeln!(output, "task = {}", quote_toml(&bundle.task)).map_err(|error| error.to_string())?;
    writeln!(output, "base_commit = {}", quote_toml(&bundle.base_commit))
        .map_err(|error| error.to_string())?;
    writeln!(output, "{target_key} = {}", quote_toml(target_value))
        .map_err(|error| error.to_string())?;
    writeln!(output, "reason = {}", quote_toml(&bundle.reason))
        .map_err(|error| error.to_string())?;
    writeln!(output, "findings = [").map_err(|error| error.to_string())?;
    for finding in &bundle.findings {
        writeln!(output, "  {},", quote_toml(finding)).map_err(|error| error.to_string())?;
    }
    writeln!(output, "]").map_err(|error| error.to_string())?;
    for entry in bundle.files.values() {
        writeln!(output, "\n[[file]]").map_err(|error| error.to_string())?;
        writeln!(output, "path = {}", quote_toml(&entry.path))
            .map_err(|error| error.to_string())?;
        writeln!(output, "before_sha256 = {}", quote_toml(&entry.before))
            .map_err(|error| error.to_string())?;
        let after = match &entry.after {
            AfterState::Present(hash) => hash.as_str(),
            AfterState::Deleted => DELETED_AFTER,
        };
        writeln!(output, "after_sha256 = {}", quote_toml(after))
            .map_err(|error| error.to_string())?;
    }
    for (key, entries) in [
        (RETIRE_KEY, &bundle.retire),
        (RETIRE_SUPPORT_KEY, &bundle.retire_support),
    ] {
        for entry in entries.values() {
            render_retire(&mut output, key, entry).map_err(|error| error.to_string())?;
        }
    }
    Ok(output)
}
