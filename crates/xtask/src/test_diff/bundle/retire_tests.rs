use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::git_base::BaseUse;
use crate::harness_workspace_tests::{fresh_directory, repository_root};
use crate::test_diff::{Files, Rule, approval, compare_files, compare_lists, scan};

use super::command::{
    DraftMode, RetireDraft, check_bundle_file, draft_bundle_with, message_trailers,
    minimal_changed_files,
};
use super::parse::{AfterState, BUNDLES_DIR, parse};
use super::{Findings, compare_findings_and_files};

const CASES_FILE: &str = "harness/test-diff/retire-cases.toml";
const CASE_BASE_COMMIT: &str = "1111111111111111111111111111111111111111";
const CASE_TARGET_TREE: &str = "2222222222222222222222222222222222222222";
const CASE_REASON: &str = "은퇴 사례 묶음의 상위 승인 사유를 적어 둔다";
const RETIRE_REASON: &str =
    "옛 합계 경로를 제품에서 지우면서 그 경로만 검사하던 테스트를 은퇴시킨다";
const SAMPLE_LIB: &str = "crates/sample/src/lib.rs";
const RETIRED_FINDING: &str = "test-diff:removed:sample tests::legacy_total_adds";
const RETIRED_SYMBOL: &str = "crates/sample/src/lib.rs::legacy_total";

const BASE_LIB: &str = "pub fn legacy_total(left: u32, right: u32) -> u32 {\n    left.saturating_add(right)\n}\n\npub fn kept(value: u32) -> u32 {\n    value\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn legacy_total_adds() {\n        assert_eq!(legacy_total(1, 2), 3, \"sum\");\n    }\n\n    #[test]\n    fn kept_returns() {\n        assert_eq!(kept(4), 4, \"same\");\n    }\n}\n";
const HEAD_LIB: &str = "pub fn kept(value: u32) -> u32 {\n    value\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn kept_returns() {\n        assert_eq!(kept(4), 4, \"same\");\n    }\n}\n";
const KEPT_SYMBOL_LIB: &str = "pub fn legacy_total(left: u32, right: u32) -> u32 {\n    left.saturating_add(right)\n}\n\npub fn kept(value: u32) -> u32 {\n    value\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn kept_returns() {\n        assert_eq!(kept(4), 4, \"same\");\n    }\n}\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expectation {
    Approved,
    Rejected,
    ParseError,
}

fn expectation(text: &str) -> Expectation {
    match text {
        "approved" => Expectation::Approved,
        "rejected" => Expectation::Rejected,
        "parse-error" => Expectation::ParseError,
        other => panic!("unknown expectation {other}"),
    }
}

fn texts(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_array)
        .expect("case field must be an array")
        .iter()
        .map(|entry| String::from(entry.as_str().expect("string entry")))
        .collect()
}

fn sample_files(sources: &toml::Table) -> Files {
    let mut files = BTreeMap::from([
        (
            String::from("Cargo.toml"),
            b"[workspace]\nmembers = [\"crates/sample\"]\n".to_vec(),
        ),
        (
            String::from("crates/sample/Cargo.toml"),
            b"[package]\nname = \"sample\"\n".to_vec(),
        ),
    ]);
    for (path, body) in sources {
        files.insert(
            path.clone(),
            body.as_str().expect("source text").as_bytes().to_vec(),
        );
    }
    files
}

fn list_findings(case: &toml::Table) -> Findings {
    let mut findings: Findings = texts(case.get("unlisted"))
        .into_iter()
        .map(|name| {
            crate::check_support::Finding::whole_file("cargo nextest list", Rule::NotListed(name))
        })
        .collect();
    if let Some(count) = case.get("count").and_then(toml::Value::as_array) {
        let numbers: Vec<usize> = count
            .iter()
            .map(|value| {
                usize::try_from(value.as_integer().expect("count integer")).expect("count")
            })
            .collect();
        let [base, current] = numbers.as_slice() else {
            panic!("count must have two numbers");
        };
        findings.insert(crate::check_support::Finding::whole_file(
            "cargo nextest list",
            Rule::CountDecreased {
                base: *base,
                current: *current,
            },
        ));
    }
    findings
}

fn case_bundle_text(
    case: &toml::Table,
    before: &Files,
    current: &Files,
    source: &Findings,
) -> String {
    let mut table = toml::Table::new();
    table.insert(String::from("task"), toml::Value::from("H-99"));
    table.insert(
        String::from("base_commit"),
        toml::Value::from(CASE_BASE_COMMIT),
    );
    table.insert(
        String::from("target_tree"),
        toml::Value::from(CASE_TARGET_TREE),
    );
    table.insert(String::from("reason"), toml::Value::from(CASE_REASON));
    table.insert(
        String::from("findings"),
        toml::Value::Array(
            texts(case.get("findings"))
                .into_iter()
                .map(toml::Value::from)
                .collect(),
        ),
    );
    let entries = minimal_changed_files(before, current, source).expect("minimal files");
    let rows: Vec<toml::Value> = entries
        .values()
        .map(|entry| {
            let mut row = toml::Table::new();
            row.insert(String::from("path"), toml::Value::from(entry.path.as_str()));
            row.insert(
                String::from("before_sha256"),
                toml::Value::from(entry.before.as_str()),
            );
            let after = match &entry.after {
                AfterState::Present(hash) => hash.as_str(),
                AfterState::Deleted => "deleted",
            };
            row.insert(String::from("after_sha256"), toml::Value::from(after));
            toml::Value::Table(row)
        })
        .collect();
    table.insert(String::from("file"), toml::Value::Array(rows));
    for key in ["retire", "retire_support"] {
        if let Some(section) = case.get(key) {
            table.insert(String::from(key), section.clone());
        }
    }
    table.to_string()
}

fn run_case(case: &toml::Table) -> Vec<String> {
    let name = case
        .get("name")
        .and_then(toml::Value::as_str)
        .expect("name");
    let expect = expectation(
        case.get("expect")
            .and_then(toml::Value::as_str)
            .expect("expect"),
    );
    let contains = texts(case.get("contains"));
    let before = sample_files(
        case.get("base")
            .and_then(toml::Value::as_table)
            .expect("base"),
    );
    let current = sample_files(
        case.get("current")
            .and_then(toml::Value::as_table)
            .expect("current"),
    );
    let (source, _) = compare_files(&before, &current);
    let mut findings = source.clone();
    findings.extend(list_findings(case));
    let text = case_bundle_text(case, &before, &current, &source);
    let parsed = parse(&format!("{BUNDLES_DIR}/H-99.toml"), &text);
    let problems = match (expect, parsed) {
        (Expectation::ParseError, Err(failure)) => vec![failure],
        (Expectation::ParseError, Ok(_)) => panic!("{name}: parse must fail"),
        (Expectation::Approved | Expectation::Rejected, Err(failure)) => {
            panic!("{name}: parse failed: {failure}")
        }
        (Expectation::Approved | Expectation::Rejected, Ok(bundle)) => {
            compare_findings_and_files(&bundle, (&before, &current), &findings)
        }
    };
    match expect {
        Expectation::Approved => assert!(problems.is_empty(), "{name}: {problems:?}"),
        Expectation::Rejected | Expectation::ParseError => {
            assert!(!problems.is_empty(), "{name}: must be rejected");
            assert!(!contains.is_empty(), "{name}: needs an expected diagnostic");
        }
    }
    for expected in &contains {
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains(expected.as_str())),
            "{name}: missing {expected:?} in {problems:?}"
        );
    }
    problems
}

#[test]
fn retire_cases_approve_only_when_the_product_symbol_is_gone() {
    let text = fs::read_to_string(repository_root().join(CASES_FILE)).expect("cases");
    let parsed: toml::Table = text.parse().expect("cases toml");
    let cases = parsed
        .get("case")
        .and_then(toml::Value::as_array)
        .expect("case list");
    let mut names = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for case in cases {
        let table = case.as_table().expect("case table");
        let name = table
            .get("name")
            .and_then(toml::Value::as_str)
            .expect("name");
        assert!(names.insert(String::from(name)), "duplicate case {name}");
        kinds.insert(String::from(
            table
                .get("expect")
                .and_then(toml::Value::as_str)
                .expect("expect"),
        ));
        run_case(table);
    }
    assert_eq!(
        kinds,
        BTreeSet::from([
            String::from("approved"),
            String::from("parse-error"),
            String::from("rejected"),
        ])
    );
}

#[test]
fn existing_bundles_parse_without_retire_and_keep_their_counts() {
    let pre_retire = BTreeSet::from(["CI-1", "CI-2", "CI-3", "DIAG-1", "S-24", "T-11"]);
    let directory = repository_root().join(BUNDLES_DIR);
    let mut seen = BTreeSet::new();
    for entry in fs::read_dir(&directory).expect("bundles") {
        let path = entry.expect("entry").path();
        let label = format!(
            "{BUNDLES_DIR}/{}",
            path.file_name()
                .and_then(|name| name.to_str())
                .expect("name")
        );
        let bundle = parse(&label, &fs::read_to_string(&path).expect("read")).expect("parse");
        let stem = path
            .file_stem()
            .and_then(|name| name.to_str())
            .expect("stem")
            .to_owned();
        if !pre_retire.contains(stem.as_str()) {
            continue;
        }
        assert!(bundle.retire.is_empty(), "{label}");
        assert!(bundle.retire_support.is_empty(), "{label}");
        assert_eq!(bundle.approved_count(), bundle.findings.len(), "{label}");
        for file in bundle.files.values() {
            match &file.after {
                AfterState::Present(hash) => assert_eq!(hash.len(), 64, "{label}"),
                AfterState::Deleted => panic!("{label}: pre-retire bundles never delete files"),
            }
        }
        seen.insert(stem);
    }
    let expected: BTreeSet<String> = pre_retire.iter().map(|name| (*name).to_owned()).collect();
    assert_eq!(seen, expected);
}

fn git(root: &Path, args: &[&str]) -> String {
    let result = crate::git_base::git(root)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git");
    assert!(
        result.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .expect("utf8")
        .trim()
        .to_owned()
}

fn write_files(root: &Path, files: &Files) {
    for (relative, bytes) in files {
        let full = root.join(relative);
        fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
        fs::write(full, bytes).expect("write");
    }
}

fn lib_files(lib: &str) -> Files {
    let mut sources = toml::Table::new();
    sources.insert(String::from(SAMPLE_LIB), toml::Value::from(lib));
    sample_files(&sources)
}

struct RetireRepo {
    root: PathBuf,
    bundle_commit: String,
    merge: String,
    bundle_path: String,
    before: Files,
    after: Files,
}

impl Drop for RetireRepo {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.root);
    }
}

fn filled_draft(root: &Path, base: &str, feature: &str) -> String {
    draft_bundle_with(
        root,
        "H-99",
        base,
        feature,
        (DraftMode::MergeHead, RetireDraft::Included),
    )
    .expect("draft")
    .replace("승인 사유를 적는다", CASE_REASON)
    .replace("은퇴 사유를 적는다", RETIRE_REASON)
    .replace("제품 심볼을 적는다", RETIRED_SYMBOL)
}

fn setup_retire_merge(label: &str, after_lib: &str) -> RetireRepo {
    let root = fresh_directory(&repository_root(), label);
    let before = lib_files(BASE_LIB);
    let after = lib_files(after_lib);
    git(&root, &["init", "--quiet", "-b", "master"]);
    write_files(&root, &before);
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "base"]);
    let base = git(&root, &["rev-parse", "HEAD"]);
    git(&root, &["checkout", "--quiet", "-b", "feature"]);
    write_files(&root, &after);
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "retire legacy total"]);
    let feature = git(&root, &["rev-parse", "HEAD"]);
    git(&root, &["checkout", "--quiet", "master"]);
    let bundle_path = format!("{BUNDLES_DIR}/H-99.toml");
    let full = root.join(&bundle_path);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(&full, filled_draft(&root, &base, &feature)).expect("write bundle");
    git(&root, &["add", &bundle_path]);
    git(&root, &["commit", "--quiet", "-m", "main bundle"]);
    let bundle_commit = git(&root, &["rev-parse", "HEAD"]);
    git(
        &root,
        &["update-ref", "refs/remotes/origin/master", &bundle_commit],
    );
    git(&root, &["checkout", "--quiet", "-b", "merge-check"]);
    let trailers = message_trailers(&root, Path::new(&bundle_path)).expect("trailers");
    let message = format!("Merge H-99: retire legacy total\n\n{trailers}");
    git(
        &root,
        &["merge", "--quiet", "--no-ff", "-m", &message, "feature"],
    );
    let merge = git(&root, &["rev-parse", "HEAD"]);
    RetireRepo {
        root,
        bundle_commit,
        merge,
        bundle_path,
        before,
        after,
    }
}

fn evaluate_with_lists(repo: &RetireRepo, base: &str, dropped: usize) -> (usize, String) {
    let (mut findings, _) = compare_files(&repo.before, &repo.after);
    let expected: BTreeSet<String> = scan(&repo.before).tests.keys().cloned().collect();
    let listed: BTreeSet<String> = scan(&repo.after)
        .tests
        .keys()
        .skip(dropped)
        .cloned()
        .collect();
    findings.extend(compare_lists(&expected, &listed));
    let mut output = Vec::new();
    let remaining = approval::apply_for_base_to(
        (&repo.root, base),
        (&repo.before, &repo.after),
        findings,
        BaseUse::Ancestor,
        &mut output,
    )
    .expect("evaluate");
    (
        remaining.len(),
        String::from_utf8(output).expect("utf8 diagnostics"),
    )
}

#[test]
fn retired_test_passes_the_live_merge_with_list_findings_and_one_counted_trailer() {
    let repo = setup_retire_merge("retire-live-approved", HEAD_LIB);
    let trailers = message_trailers(&repo.root, Path::new(&repo.bundle_path)).expect("trailers");
    assert!(trailers.contains("Test-Diff-Findings: 1"), "{trailers}");
    let (remaining, diagnostics) = evaluate_with_lists(&repo, &repo.bundle_commit, 0);
    assert_eq!(remaining, 0, "{diagnostics}");
    let (extra_drop, extra_diagnostics) = evaluate_with_lists(&repo, &repo.bundle_commit, 1);
    assert!(extra_drop > 0, "an extra unlisted test must stay blocked");
    assert!(
        extra_diagnostics.contains("not-listed:sample tests::kept_returns"),
        "{extra_diagnostics}"
    );
    let problems = check_bundle_file(
        &repo.root,
        Path::new(&repo.bundle_path),
        &repo.bundle_commit,
        &repo.merge,
    )
    .expect("check");
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn retired_test_is_rejected_in_the_live_merge_when_the_symbol_survives() {
    let repo = setup_retire_merge("retire-live-kept-symbol", KEPT_SYMBOL_LIB);
    let (remaining, diagnostics) = evaluate_with_lists(&repo, &repo.bundle_commit, 0);
    assert!(
        remaining > 0,
        "surviving symbol must keep the removal blocked"
    );
    assert!(
        diagnostics.contains("병합 머리의 제품 코드에 심볼이 남아 있다"),
        "{diagnostics}"
    );
}

#[test]
fn draft_lists_retire_candidates_only_on_request_and_with_placeholders_that_fail_parsing() {
    let root = fresh_directory(&repository_root(), "retire-draft");
    let before = lib_files(BASE_LIB);
    let after = lib_files(HEAD_LIB);
    git(&root, &["init", "--quiet", "-b", "master"]);
    write_files(&root, &before);
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "base"]);
    let base = git(&root, &["rev-parse", "HEAD"]);
    git(&root, &["checkout", "--quiet", "-b", "feature"]);
    write_files(&root, &after);
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "retire"]);
    let feature = git(&root, &["rev-parse", "HEAD"]);
    let refused = draft_bundle_with(
        &root,
        "H-99",
        &base,
        &feature,
        (DraftMode::MergeHead, RetireDraft::Excluded),
    )
    .expect_err("removal needs --retire");
    assert!(refused.contains("--retire"), "{refused}");
    let drafted = draft_bundle_with(
        &root,
        "H-99",
        &base,
        &feature,
        (DraftMode::MergeHead, RetireDraft::Included),
    )
    .expect("draft");
    assert!(drafted.contains("[[retire]]"), "{drafted}");
    assert!(drafted.contains(RETIRED_FINDING), "{drafted}");
    assert!(drafted.contains("findings = [\n]"), "{drafted}");
    let with_reason = drafted.replace("승인 사유를 적는다", CASE_REASON);
    let placeholder = parse(&format!("{BUNDLES_DIR}/H-99.toml"), &with_reason)
        .expect_err("placeholders must be replaced");
    assert!(placeholder.contains("자리표시"), "{placeholder}");
    let filled = filled_draft(&root, &base, &feature);
    let bundle = parse(&format!("{BUNDLES_DIR}/H-99.toml"), &filled).expect("filled draft");
    assert_eq!(bundle.approved_count(), 1);
    let (source, _) = compare_files(&before, &after);
    assert!(
        compare_findings_and_files(&bundle, (&before, &after), &source).is_empty(),
        "{filled}"
    );
    let _ignored = fs::remove_dir_all(&root);
}

fn named_case(name: &str) -> toml::Table {
    let text = fs::read_to_string(repository_root().join(CASES_FILE)).expect("cases");
    let parsed: toml::Table = text.parse().expect("cases toml");
    parsed
        .get("case")
        .and_then(toml::Value::as_array)
        .expect("case list")
        .iter()
        .filter_map(toml::Value::as_table)
        .find(|table| table.get("name").and_then(toml::Value::as_str) == Some(name))
        .cloned()
        .expect("named case")
}

fn case_notes(name: &str) -> Vec<String> {
    let case = named_case(name);
    let before = sample_files(
        case.get("base")
            .and_then(toml::Value::as_table)
            .expect("base"),
    );
    let current = sample_files(
        case.get("current")
            .and_then(toml::Value::as_table)
            .expect("current"),
    );
    let (source, _) = compare_files(&before, &current);
    let text = case_bundle_text(&case, &before, &current, &source);
    let bundle = parse(&format!("{BUNDLES_DIR}/H-99.toml"), &text).expect("parse");
    super::retire::leftover_notes(&bundle, &before, &current)
}

#[test]
fn surviving_shared_and_testkit_definitions_are_shown_to_the_approver() {
    let shared = case_notes("shared-product-type-used-by-another-file-may-survive");
    assert_eq!(shared.len(), 1, "{shared:?}");
    assert!(
        shared.iter().any(|note| note.contains("공용 정의")
            && note.contains("Widget(crates/sample/src/widget.rs)")),
        "{shared:?}"
    );
    let testkit = case_notes("testkit-crate-definition-may-survive");
    assert_eq!(testkit.len(), 1, "{testkit:?}");
    assert!(
        testkit.iter().any(|note| note.contains("testkit 계열")
            && note.contains("FakeSource(crates/testkit-fakes/src/lib.rs)")),
        "{testkit:?}"
    );
    assert_eq!(case_notes("retire-approved"), Vec::<String>::new());
}

fn case_files(name: &str) -> (Files, Files) {
    let case = named_case(name);
    let before = sample_files(
        case.get("base")
            .and_then(toml::Value::as_table)
            .expect("base"),
    );
    let current = sample_files(
        case.get("current")
            .and_then(toml::Value::as_table)
            .expect("current"),
    );
    (before, current)
}

fn setup_case_merge(label: &str, name: &str) -> (RetireRepo, String) {
    let root = fresh_directory(&repository_root(), label);
    let (before, after) = case_files(name);
    git(&root, &["init", "--quiet", "-b", "master"]);
    write_files(&root, &before);
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "base"]);
    let base = git(&root, &["rev-parse", "HEAD"]);
    git(&root, &["checkout", "--quiet", "-b", "feature"]);
    for path in before.keys().filter(|path| !after.contains_key(*path)) {
        fs::remove_file(root.join(path)).expect("remove");
    }
    write_files(&root, &after);
    git(&root, &["add", "-A", "."]);
    git(&root, &["commit", "--quiet", "-m", "retire legacy total"]);
    let feature = git(&root, &["rev-parse", "HEAD"]);
    git(&root, &["checkout", "--quiet", "master"]);
    let drafted = filled_draft(&root, &base, &feature);
    let bundle_path = format!("{BUNDLES_DIR}/H-99.toml");
    let full = root.join(&bundle_path);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(&full, &drafted).expect("write bundle");
    git(&root, &["add", &bundle_path]);
    git(&root, &["commit", "--quiet", "-m", "main bundle"]);
    let bundle_commit = git(&root, &["rev-parse", "HEAD"]);
    git(
        &root,
        &["update-ref", "refs/remotes/origin/master", &bundle_commit],
    );
    git(&root, &["checkout", "--quiet", "-b", "merge-check"]);
    let trailers = message_trailers(&root, Path::new(&bundle_path)).expect("trailers");
    let message = format!("Merge H-99: retire legacy total\n\n{trailers}");
    git(
        &root,
        &["merge", "--quiet", "--no-ff", "-m", &message, "feature"],
    );
    let merge = git(&root, &["rev-parse", "HEAD"]);
    (
        RetireRepo {
            root,
            bundle_commit,
            merge,
            bundle_path,
            before,
            after,
        },
        drafted,
    )
}

#[test]
fn renamed_shared_definition_is_shown_to_the_approver() {
    let notes = case_notes("shared-definition-renamed-may-survive-with-confirmation");
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes.iter().any(|note| note.contains("공용 정의")
            && note.contains("Widget(이름만 바꾼 같은 본문: crates/sample/src/widget.rs::Gadget)")),
        "{notes:?}"
    );
}

#[test]
fn draft_records_the_confirmation_list_and_the_merge_check_prints_it() {
    let (repo, drafted) = setup_case_merge(
        "retire-live-confirmation",
        "shared-product-type-used-by-another-file-may-survive",
    );
    assert!(
        drafted.contains("\n  \"공용 정의: Widget(crates/sample/src/widget.rs)\",\n"),
        "{drafted}"
    );
    let problems = check_bundle_file(
        &repo.root,
        Path::new(&repo.bundle_path),
        &repo.bundle_commit,
        &repo.merge,
    )
    .expect("check");
    assert!(problems.is_empty(), "{problems:?}");
    let (remaining, diagnostics) = evaluate_with_lists(&repo, &repo.bundle_commit, 0);
    assert_eq!(remaining, 0, "{diagnostics}");
    assert!(
        diagnostics.contains("은퇴 확인(test-diff:removed:sample tests::legacy_total_adds)")
            && diagnostics.contains("Widget(crates/sample/src/widget.rs)"),
        "{diagnostics}"
    );
}

#[test]
fn draft_without_leftovers_records_an_empty_confirmation_list() {
    let (repo, drafted) = setup_case_merge("retire-live-empty-confirmation", "retire-approved");
    assert!(drafted.contains("confirm = [\n]"), "{drafted}");
    let (remaining, diagnostics) = evaluate_with_lists(&repo, &repo.bundle_commit, 0);
    assert_eq!(remaining, 0, "{diagnostics}");
    assert!(!diagnostics.contains("은퇴 확인"), "{diagnostics}");
}
