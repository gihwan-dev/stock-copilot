use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use crate::check_support::{Finding, read_text, workspace_root};
use crate::git_base;
use crate::test_diff::approval::{approvable_rule, commit, digest, git, is_ancestor, valid_task};
use crate::test_diff::{
    Files, RootScans, Rule, base_files, compare_files, current_files, in_scope,
};

use super::parse::{
    AfterState, BUNDLES_DIR, Bundle, Confirmation, DRAFT_REASON, FileEntry, RETIRE_DRAFT_REASON,
    RetireEntry, SymbolEntry, Target, parse, render,
};
use super::retire::{confirmations, implicit_allowances, leftover_notes};
use super::{
    TrailerPolicy, check_intro_isolation_path, commit_parents, compare_findings_and_files,
    current_worktree_tree, trailer_problems, tree_of,
};

const WORKTREE_TARGET: &str = "WORKTREE";
const RETIRE_FLAG: &str = "--retire";
const MODE_FLAG: &str = "--mode";

type Findings = BTreeSet<Finding<Rule>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetireDraft {
    Excluded,
    Included,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DraftMode {
    Auto,
    MergeHead,
    TargetCommit,
    TargetTree,
}

fn write_stderr(message: &str) {
    let _ignored = writeln!(std::io::stderr().lock(), "{message}");
}

fn write_stdout(message: &str) -> ExitCode {
    if std::io::stdout()
        .lock()
        .write_all(message.as_bytes())
        .is_ok()
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn parse_mode(value: &str) -> Result<DraftMode, String> {
    match value {
        "merge-head" => Ok(DraftMode::MergeHead),
        "target-commit" => Ok(DraftMode::TargetCommit),
        "target-tree" => Ok(DraftMode::TargetTree),
        _ => Err(format!(
            "알 수 없는 모드다(merge-head|target-commit|target-tree): {value}"
        )),
    }
}

fn merge_preview_files(root: &Path, base: &str, target: &str) -> Result<Files, String> {
    if git(root, &["merge-base", base, target]).is_none() {
        return Err(format!(
            "기준 커밋 {base}와 대상 커밋 {target}의 공통 조상이 없다"
        ));
    }
    let tree = git(root, &["merge-tree", "--write-tree", base, target])
        .and_then(|output| output.lines().next().map(String::from))
        .filter(|value| git_base::is_commit_id(value))
        .ok_or_else(|| {
            format!("기준 커밋 {base}와 대상 커밋 {target}의 가상 병합에 충돌이 있거나 실패했다")
        })?;
    base_files(root, &tree)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetFilesMode {
    DirectOnly,
    PreviewMerge,
}

fn resolve_target_files(
    root: &Path,
    base: &str,
    target: &str,
    mode: TargetFilesMode,
) -> Result<Files, String> {
    if target == WORKTREE_TARGET {
        return current_files(root);
    }
    if !git_base::is_commit_id(target) || commit(root, target).as_deref() != Some(target) {
        return Err(format!("대상 커밋을 찾지 못했다: {target}"));
    }
    if is_ancestor(root, base, target) {
        return base_files(root, target);
    }
    match mode {
        TargetFilesMode::PreviewMerge => merge_preview_files(root, base, target),
        TargetFilesMode::DirectOnly => Err(format!(
            "기준 커밋 {base}가 대상 커밋 {target}의 조상이 아니다"
        )),
    }
}

fn compare_paths(scans: &RootScans, after: &Files, paths: &BTreeSet<String>) -> Findings {
    let mut present = Files::new();
    let mut deleted = BTreeSet::new();
    for path in paths {
        match after.get(path) {
            Some(bytes) => {
                present.insert(path.clone(), bytes.clone());
            }
            None => {
                deleted.insert(path.clone());
            }
        }
    }
    scans.compare_changes(&present, &deleted)
}

fn prune_unneeded_files(
    scans: &RootScans,
    after: &Files,
    changed: &[String],
    expected: &Findings,
) -> BTreeSet<String> {
    let mut selected: BTreeSet<String> = changed.iter().cloned().collect();
    for path in changed {
        let mut candidate = selected.clone();
        candidate.remove(path);
        if &compare_paths(scans, after, &candidate) == expected {
            selected = candidate;
        }
    }
    selected
}

pub(super) fn minimal_changed_files(
    before: &Files,
    after: &Files,
    expected: &Findings,
) -> Result<BTreeMap<String, FileEntry>, String> {
    let scans = RootScans::new(before);
    let changed: Vec<String> = before
        .iter()
        .filter(|(path, old)| in_scope(path) && after.get(*path) != Some(*old))
        .map(|(path, _)| path.clone())
        .collect();
    let mut selected: BTreeSet<String> = changed
        .iter()
        .filter(|path| !compare_paths(&scans, after, &BTreeSet::from([(*path).clone()])).is_empty())
        .cloned()
        .collect();
    let candidates: Vec<String> = if &compare_paths(&scans, after, &selected) == expected {
        selected.iter().cloned().collect()
    } else {
        changed
    };
    selected = prune_unneeded_files(&scans, after, &candidates, expected);
    if &compare_paths(&scans, after, &selected) != expected {
        return Err(String::from(
            "변경된 기존 .rs 파일 해시만으로 지적 집합을 재현하지 못했다",
        ));
    }
    let mut entries = BTreeMap::new();
    for path in selected {
        let old = before
            .get(&path)
            .ok_or_else(|| format!("기준 파일이 없다: {path}"))?;
        let after_state = after
            .get(&path)
            .map_or(AfterState::Deleted, |new| AfterState::Present(digest(new)));
        entries.insert(
            path.clone(),
            FileEntry {
                path,
                before: digest(old),
                after: after_state,
            },
        );
    }
    Ok(entries)
}

fn select_target(root: &Path, base: &str, target: &str, mode: DraftMode) -> Result<Target, String> {
    if target == WORKTREE_TARGET {
        return match mode {
            DraftMode::Auto | DraftMode::TargetTree => {
                Ok(Target::Tree(current_worktree_tree(root)?))
            }
            DraftMode::MergeHead | DraftMode::TargetCommit => Err(String::from(
                "WORKTREE 대상에는 target-tree 모드만 사용할 수 있다",
            )),
        };
    }
    let parents = commit_parents(root, target)
        .ok_or_else(|| format!("대상 커밋 부모를 읽지 못했다: {target}"))?;
    let is_direct_merge = parents.len() == 2 && parents.first().map(String::as_str) == Some(base);
    match mode {
        DraftMode::Auto => {
            if is_direct_merge {
                Ok(Target::Commit(String::from(target)))
            } else {
                Ok(Target::MergeHead(String::from(target)))
            }
        }
        DraftMode::MergeHead => Ok(Target::MergeHead(String::from(target))),
        DraftMode::TargetCommit => {
            if !is_direct_merge {
                return Err(format!(
                    "target-commit 모드는 첫 부모가 기준 커밋인 2부모 병합 커밋만 받는다: {target}"
                ));
            }
            Ok(Target::Commit(String::from(target)))
        }
        DraftMode::TargetTree => {
            let tree = tree_of(root, target)
                .ok_or_else(|| format!("대상 트리 해시를 읽지 못했다: {target}"))?;
            Ok(Target::Tree(tree))
        }
    }
}

pub(crate) fn draft_bundle(
    root: &Path,
    task: &str,
    base: &str,
    target: &str,
    mode: DraftMode,
) -> Result<String, String> {
    draft_bundle_with(root, task, base, target, (mode, RetireDraft::Excluded))
}

fn placeholder_entry(finding: String, subject: &str) -> (String, RetireEntry) {
    (
        finding.clone(),
        RetireEntry {
            finding,
            subject: String::from(subject),
            symbols: vec![SymbolEntry::Placeholder],
            reason: String::from(RETIRE_DRAFT_REASON),
            confirm: Confirmation::Absent,
        },
    )
}

fn support_candidates(
    findings: &Findings,
    implicit: &BTreeSet<String>,
) -> BTreeMap<String, RetireEntry> {
    findings
        .iter()
        .filter_map(|item| match &item.rule {
            Rule::SupportRemoved(subject) if !implicit.contains(&item.rule.to_string()) => {
                Some(placeholder_entry(item.rule.to_string(), subject))
            }
            Rule::SupportRemoved(_)
            | Rule::Removed(_)
            | Rule::Modified(_)
            | Rule::NotListed(_)
            | Rule::CountDecreased { .. }
            | Rule::Unreachable(_)
            | Rule::SupportModified(_)
            | Rule::Shadowing(_) => None,
        })
        .collect()
}

fn retire_candidates(findings: &Findings) -> BTreeMap<String, RetireEntry> {
    findings
        .iter()
        .filter_map(|item| match &item.rule {
            Rule::Removed(test) => Some(placeholder_entry(item.rule.to_string(), test)),
            Rule::Modified(_)
            | Rule::NotListed(_)
            | Rule::CountDecreased { .. }
            | Rule::Unreachable(_)
            | Rule::SupportRemoved(_)
            | Rule::SupportModified(_)
            | Rule::Shadowing(_) => None,
        })
        .collect()
}

fn draft_allowances(
    bundle: &mut Bundle,
    before: &Files,
    findings: &Findings,
    retire_draft: RetireDraft,
) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    if retire_draft == RetireDraft::Included {
        let collateral = implicit_allowances(bundle, before, findings);
        bundle.retire_support = support_candidates(findings, &collateral);
    }
    let implicit = implicit_allowances(bundle, before, findings);
    let explicit = bundle.approved_findings();
    let disallowed: Vec<String> = findings
        .iter()
        .map(|item| item.rule.to_string())
        .filter(|name| !implicit.contains(name) && !explicit.contains(name))
        .filter(|name| {
            findings
                .iter()
                .any(|item| item.rule.to_string() == *name && !approvable_rule(&item.rule))
        })
        .collect();
    if !disallowed.is_empty() {
        let hint = match retire_draft {
            RetireDraft::Excluded => " (기존 테스트 은퇴는 --retire로 초안을 만든다)",
            RetireDraft::Included => "",
        };
        return Err(format!(
            "승인 묶음으로 승인할 수 없는 지적이 있다: {}{hint}",
            disallowed.join(", ")
        ));
    }
    Ok((implicit, explicit))
}

pub(crate) fn draft_bundle_with(
    root: &Path,
    task: &str,
    base: &str,
    target: &str,
    options: (DraftMode, RetireDraft),
) -> Result<String, String> {
    let (mode, retire_draft) = options;
    if !valid_task(task) {
        return Err(format!("작업 ID 형식이 잘못됐다: {task}"));
    }
    if !git_base::is_commit_id(base) || commit(root, base).as_deref() != Some(base) {
        return Err(format!("기준 커밋은 존재하는 40자리 ID여야 한다: {base}"));
    }
    let files_mode = match mode {
        DraftMode::Auto | DraftMode::MergeHead => TargetFilesMode::PreviewMerge,
        DraftMode::TargetCommit | DraftMode::TargetTree => TargetFilesMode::DirectOnly,
    };
    let before = base_files(root, base)?;
    let after = resolve_target_files(root, base, target, files_mode)?;
    let (findings, _) = compare_files(&before, &after);
    if findings.is_empty() {
        return Err(String::from("해당 구간에 test-diff 지적이 없다"));
    }
    let retire = match retire_draft {
        RetireDraft::Included => retire_candidates(&findings),
        RetireDraft::Excluded => BTreeMap::new(),
    };
    let mut bundle = Bundle {
        task: String::from(task),
        base_commit: String::from(base),
        target: Target::Tree(String::from(base)),
        reason: String::from(DRAFT_REASON),
        findings: BTreeSet::new(),
        files: BTreeMap::new(),
        retire,
        retire_support: BTreeMap::new(),
    };
    let (implicit, explicit) = draft_allowances(&mut bundle, &before, &findings, retire_draft)?;
    bundle.files = minimal_changed_files(&before, &after, &findings)?;
    bundle.target = select_target(root, base, target, mode)?;
    let confirmed = confirmations(&bundle, &before, &after);
    for (finding, lines) in confirmed.lines {
        if let Some(entry) = bundle.retire.get_mut(&finding) {
            entry.confirm = Confirmation::Listed(lines);
        }
    }
    for note in &confirmed.notes {
        write_stderr(note);
    }
    bundle.findings = findings
        .iter()
        .map(|item| item.rule.to_string())
        .filter(|name| !implicit.contains(name) && !explicit.contains(name))
        .collect();
    render(&bundle)
}

fn check_merge_head_binding(
    root: &Path,
    bundle: &Bundle,
    merge_head: &str,
    base: &str,
    target: &str,
) -> Vec<String> {
    let canonical_path = format!("{BUNDLES_DIR}/{}.toml", bundle.task);
    if target == WORKTREE_TARGET {
        let pending = commit(root, "MERGE_HEAD");
        let base_ok = base == bundle.base_commit
            || check_intro_isolation_path(root, &bundle.base_commit, &canonical_path, base).is_ok();
        if pending.as_deref() == Some(merge_head) && base_ok {
            return Vec::new();
        }
        return vec![format!(
            "구간 불일치: WORKTREE가 merge_head={merge_head}, base_commit={} 병합 상태가 아니다(base={base})",
            bundle.base_commit
        )];
    }
    let Some(parents) = commit_parents(root, target) else {
        return vec![format!("대상 커밋 부모를 읽지 못했다: {target}")];
    };
    if target == merge_head && base == bundle.base_commit {
        return Vec::new();
    }
    if parents.len() == 2
        && parents.get(1).map(String::as_str) == Some(merge_head)
        && let Some(intro) = parents.first().map(String::as_str)
        && (base == intro || base == bundle.base_commit)
    {
        return match check_intro_isolation_path(root, &bundle.base_commit, &canonical_path, intro) {
            Ok(()) => Vec::new(),
            Err((_, reason)) => vec![reason],
        };
    }
    vec![format!(
        "구간 불일치: merge_head={merge_head}, base_commit={}와 대상({base}..{target})이 맞지 않는다",
        bundle.base_commit
    )]
}

fn check_tree_binding(
    root: &Path,
    bundle: &Bundle,
    expected_tree: &str,
    base: &str,
    target: &str,
) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    if base != bundle.base_commit {
        problems.push(format!(
            "구간 불일치: base {base} != 묶음 base_commit {}",
            bundle.base_commit
        ));
    }
    let actual_tree = if target == WORKTREE_TARGET {
        current_worktree_tree(root)?
    } else {
        let valid_merge = commit_parents(root, target).is_some_and(|parents| {
            parents.len() == 2 && parents.first().map(String::as_str) == Some(base)
        });
        if !valid_merge {
            problems.push(format!(
                "병합 커밋이 아니거나 첫 부모가 기준 커밋과 다르다: {target}"
            ));
        }
        tree_of(root, target).ok_or_else(|| format!("대상 트리 해시를 읽지 못했다: {target}"))?
    };
    if actual_tree != expected_tree {
        problems.push(format!(
            "트리 해시 불일치: 실제 {actual_tree}, 묶음 {expected_tree}"
        ));
    }
    Ok(problems)
}

fn check_target_binding(
    root: &Path,
    bundle: &Bundle,
    base: &str,
    target: &str,
) -> Result<Vec<String>, String> {
    match &bundle.target {
        Target::MergeHead(merge_head) => Ok(check_merge_head_binding(
            root, bundle, merge_head, base, target,
        )),
        Target::Commit(expected) => {
            let mut problems = Vec::new();
            if target != expected || base != bundle.base_commit {
                problems.push(format!(
                    "구간 불일치: 기대 {}..{}, 실제 {base}..{target}",
                    bundle.base_commit, expected
                ));
            }
            let valid_merge = commit_parents(root, target).is_some_and(|parents| {
                parents.len() == 2 && parents.first().map(String::as_str) == Some(base)
            });
            if !valid_merge {
                problems.push(format!(
                    "병합 커밋이 아니거나 첫 부모가 기준 커밋과 다르다: {target}"
                ));
            }
            Ok(problems)
        }
        Target::Tree(expected_tree) => {
            check_tree_binding(root, bundle, expected_tree, base, target)
        }
    }
}

pub(crate) fn check_bundle_file(
    root: &Path,
    bundle_path: &Path,
    base: &str,
    target: &str,
) -> Result<Vec<String>, String> {
    if !git_base::is_commit_id(base) || commit(root, base).as_deref() != Some(base) {
        return Err(format!("기준 커밋은 존재하는 40자리 ID여야 한다: {base}"));
    }
    let resolved_path = if bundle_path.is_absolute() {
        bundle_path.to_path_buf()
    } else {
        root.join(bundle_path)
    };
    let label = bundle_path.to_string_lossy().into_owned();
    let contents = read_text(&resolved_path)?;
    let bundle = parse(&label, &contents)?;
    let files_mode = match &bundle.target {
        Target::MergeHead(merge_head) if target == merge_head => TargetFilesMode::PreviewMerge,
        Target::MergeHead(_) | Target::Commit(_) | Target::Tree(_) => TargetFilesMode::DirectOnly,
    };
    let before = base_files(root, base)?;
    let after = resolve_target_files(root, base, target, files_mode)?;
    let (findings, _) = compare_files(&before, &after);
    let mut problems = check_target_binding(root, &bundle, base, target)?;
    problems.extend(compare_findings_and_files(
        &bundle,
        (&before, &after),
        &findings,
    ));
    for note in leftover_notes(&bundle, &before, &after) {
        write_stderr(&note);
    }
    if target != WORKTREE_TARGET {
        let trailer_policy = match &bundle.target {
            Target::MergeHead(merge_head) if target == merge_head => None,
            Target::MergeHead(_) => Some(TrailerPolicy::Required),
            Target::Commit(_) | Target::Tree(_) => Some(TrailerPolicy::OptionalConsistent),
        };
        if let Some(policy) = trailer_policy {
            let canonical_bundle_path = format!("{BUNDLES_DIR}/{}.toml", bundle.task);
            problems.extend(trailer_problems(
                root,
                target,
                &canonical_bundle_path,
                bundle.approved_count(),
                policy,
            ));
        }
    }
    Ok(problems)
}

pub(crate) fn message_trailers(root: &Path, bundle_path: &Path) -> Result<String, String> {
    let resolved_path = if bundle_path.is_absolute() {
        bundle_path.to_path_buf()
    } else {
        root.join(bundle_path)
    };
    let label = bundle_path.to_string_lossy().into_owned();
    let bundle = parse(&label, &read_text(&resolved_path)?)?;
    Ok(format!(
        "Test-Diff-Bundle: {BUNDLES_DIR}/{}.toml\nTest-Diff-Findings: {}\n",
        bundle.task,
        bundle.approved_count()
    ))
}

fn draft_options(flags: &[String]) -> Result<(DraftMode, RetireDraft), String> {
    let mut mode = DraftMode::Auto;
    let mut retire = RetireDraft::Excluded;
    let mut rest = flags;
    loop {
        match rest {
            [] => return Ok((mode, retire)),
            [flag, value, tail @ ..] if flag == MODE_FLAG && mode == DraftMode::Auto => {
                mode = parse_mode(value)?;
                rest = tail;
            }
            [flag, tail @ ..] if flag == RETIRE_FLAG && retire == RetireDraft::Excluded => {
                retire = RetireDraft::Included;
                rest = tail;
            }
            _ => return Err(String::from(DRAFT_USAGE)),
        }
    }
}

const DRAFT_USAGE: &str = "사용법: xtask test-diff-bundle draft <작업 ID> <기준 커밋> <대상 커밋|WORKTREE> [--mode merge-head|target-commit|target-tree] [--retire]";

fn run_draft(arguments: &[String]) -> Result<String, String> {
    let [task, base, target, flags @ ..] = arguments else {
        return Err(String::from(DRAFT_USAGE));
    };
    let (mode, retire) = draft_options(flags)?;
    let root = workspace_root()?;
    match retire {
        RetireDraft::Excluded => draft_bundle(&root, task, base, target, mode),
        RetireDraft::Included => draft_bundle_with(&root, task, base, target, (mode, retire)),
    }
}

fn run_check(arguments: &[String]) -> Result<Vec<String>, String> {
    let [bundle_path, base, target] = arguments else {
        return Err(String::from(
            "사용법: xtask test-diff-bundle check <묶음 파일> <기준 커밋> <대상 커밋|WORKTREE>",
        ));
    };
    let root = workspace_root()?;
    check_bundle_file(&root, Path::new(bundle_path), base, target)
}

fn run_message(arguments: &[String]) -> Result<String, String> {
    let [bundle_path] = arguments else {
        return Err(String::from(
            "사용법: xtask test-diff-bundle message <묶음 파일>",
        ));
    };
    let root = workspace_root()?;
    message_trailers(&root, Path::new(bundle_path))
}

pub(crate) fn command(arguments: &[String]) -> ExitCode {
    match arguments {
        [subcommand, rest @ ..] if subcommand == "draft" => match run_draft(rest) {
            Ok(rendered) => write_stdout(&rendered),
            Err(failure) => {
                write_stderr(&format!("test-diff-bundle: {failure}"));
                ExitCode::FAILURE
            }
        },
        [subcommand, rest @ ..] if subcommand == "check" => match run_check(rest) {
            Ok(problems) if problems.is_empty() => write_stdout("test-diff-bundle: 통과\n"),
            Ok(problems) => {
                for problem in &problems {
                    write_stderr(&format!("test-diff-bundle: {problem}"));
                }
                write_stderr(&format!("test-diff-bundle: 불일치 {}건", problems.len()));
                ExitCode::FAILURE
            }
            Err(failure) => {
                write_stderr(&format!("test-diff-bundle: {failure}"));
                ExitCode::FAILURE
            }
        },
        [subcommand, rest @ ..] if subcommand == "message" => match run_message(rest) {
            Ok(trailers) => write_stdout(&trailers),
            Err(failure) => {
                write_stderr(&format!("test-diff-bundle: {failure}"));
                ExitCode::FAILURE
            }
        },
        _ => {
            write_stderr("사용법: xtask test-diff-bundle <draft|check|message> ...");
            ExitCode::FAILURE
        }
    }
}
