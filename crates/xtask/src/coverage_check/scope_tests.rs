use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::check_support::read_text;
use crate::harness_workspace_tests::{
    copy_tree, fresh_directory, generate_lockfile, repository_root,
};

use super::lcov::parse_lcov;
use super::regions::Regions;
use super::source_role::{ReportScope, llvm_cov_scope};
use super::{
    POLICY_FILE, Policy, check_workspace, evaluate_regions, load_exceptions, parse_policy,
    unmeasured_findings,
};

const CASES_FILE: &str = "harness/coverage/cases.toml";
const WORKSPACE_EXAMPLE: &str = "harness/coverage/workspace";

fn policy(root: &Path) -> Policy {
    parse_policy(&read_text(&root.join(POLICY_FILE)).expect("read policy")).expect("parse policy")
}

fn shown<R: std::fmt::Display, I: IntoIterator<Item = R>>(findings: I) -> BTreeSet<String> {
    findings.into_iter().map(|item| item.to_string()).collect()
}

fn write_all(directory: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let target = directory.join(path);
        fs::create_dir_all(target.parent().expect("parent")).expect("create directory");
        fs::write(target, text).expect("write source");
    }
}

#[test]
fn llvm_cov_scope_follows_the_default_ignore_pattern() {
    for path in [
        "crates/domain/src/tests.rs",
        "crates/domain/src/a/tests.rs",
        "crates/domain/src/policy_fund_kind_tests.rs",
        "crates/domain/src/fund-tests.rs",
        "crates/domain/src/a__tests.rs",
        "crates/domain/src/a/tests/support.rs",
        "crates/domain/tests/order_gate.rs",
        "crates/domain/src/examples/demo.rs",
        "crates/domain/benches/speed.rs",
    ] {
        assert_eq!(
            llvm_cov_scope(Path::new(path)),
            ReportScope::DroppedAsTest,
            "{path}"
        );
    }
    for path in [
        "crates/domain/src/lib.rs",
        "crates/domain/src/_tests.rs",
        "crates/domain/src/attests.rs",
        "crates/domain/src/tests_a.rs",
        "crates/domain/src/a.tests.rs",
        "crates/domain/src/a_tests.rsx",
        "crates/domain/src/testsx/a.rs",
        "crates/domain/src/a/tests.rs/x.txt",
        "crates/domain/src/tested/a.rs",
    ] {
        assert_eq!(
            llvm_cov_scope(Path::new(path)),
            ReportScope::Reported,
            "{path}"
        );
    }
}

#[test]
fn region_findings_cover_only_files_in_the_line_report() {
    let root = repository_root();
    let measured = "crates/domain/src/measured.rs";
    let dropped = "crates/domain/src/measured/tests.rs";
    let counts = parse_lcov(
        &format!("SF:{measured}\nDA:1,1\nDA:2,1\nend_of_record\n"),
        &root,
    );
    let missed = BTreeMap::from([((2, 5, 2, 9), false), ((1, 1, 1, 4), true)]);
    let regions: Regions = BTreeMap::from([
        (String::from(measured), missed.clone()),
        (String::from(dropped), missed),
    ]);
    assert_eq!(
        shown(evaluate_regions(
            &policy(&root),
            &counts,
            &regions,
            &BTreeMap::new()
        )),
        BTreeSet::from([format!("{measured}:2: coverage:uncovered-region")])
    );
}

#[test]
fn policy_files_drop_only_modules_compiled_for_tests() {
    let root = repository_root();
    let directory = fresh_directory(&root, "coverage-test-files");
    write_all(
        &directory,
        &[
            (
                "crates/domain/src/lib.rs",
                "pub mod alpha;\npub mod beta_tests;\npub mod tests;\npub mod nested;\n#[cfg(test)]\nmod lib_tests;\n#[cfg(not(test))]\nmod gamma_tests;\n#[cfg(test)]\nmod inline_tests {}\npub fn root() {}\n",
            ),
            ("crates/domain/src/lib_tests.rs", "fn lib_check() {}\n"),
            (
                "crates/domain/src/alpha.rs",
                "#[cfg(test)]\nmod tests;\npub fn alpha() {}\n",
            ),
            (
                "crates/domain/src/alpha/tests.rs",
                "mod support;\nfn alpha_check() {}\n",
            ),
            (
                "crates/domain/src/alpha/tests/support.rs",
                "fn helper() {}\n",
            ),
            ("crates/domain/src/beta_tests.rs", "pub fn beta() {}\n"),
            (
                "crates/domain/src/tests.rs",
                "pub mod gadget;\npub fn shared() {}\n",
            ),
            ("crates/domain/src/tests/gadget.rs", "pub fn gadget() {}\n"),
            ("crates/domain/src/gamma_tests.rs", "pub fn gamma() {}\n"),
            ("crates/domain/src/inline_tests.rs", "fn orphan() {}\n"),
            ("crates/domain/src/orphan_tests.rs", "fn stray() {}\n"),
            (
                "crates/domain/src/nested/mod.rs",
                "#[cfg(test)]\nmod tests;\npub fn nested() {}\n",
            ),
            (
                "crates/domain/src/nested/tests.rs",
                "fn nested_check() {}\n",
            ),
            ("crates/domain/src/examples/demo.rs", "pub fn demo() {}\n"),
        ],
    );
    let findings =
        unmeasured_findings(&directory, &policy(&root), &BTreeMap::new()).expect("policy files");
    let expected: BTreeSet<String> = [
        "lib.rs",
        "alpha.rs",
        "beta_tests.rs",
        "tests.rs",
        "tests/gadget.rs",
        "gamma_tests.rs",
        "inline_tests.rs",
        "orphan_tests.rs",
        "nested/mod.rs",
        "examples/demo.rs",
    ]
    .into_iter()
    .map(|file| format!("crates/domain/src/{file}: coverage:unmeasured-file"))
    .collect();
    assert_eq!(shown(findings), expected);
}

#[test]
fn measured_workspace_ignores_separate_test_files() {
    let root = repository_root();
    let cases: toml::Table = read_text(&root.join(CASES_FILE))
        .expect("read coverage cases")
        .parse()
        .expect("parse coverage cases");
    let workspace_case = cases.get("workspace").expect("workspace case");
    let directory = fresh_directory(&root, "coverage-separate-tests");
    copy_tree(&root.join(WORKSPACE_EXAMPLE), &directory);
    let unrun_branch = "#[test]\nfn separate_file_branch() {\n    let value = super::super::covered(1);\n    if value != 2 {\n        panic!(\"covered changed: {value}\");\n    }\n}\n";
    for (source, declaration, test_file, text) in [
        (
            "crates/domain/src/lib.rs",
            "\n#[cfg(test)]\nmod lib_tests;\n",
            "crates/domain/src/lib_tests.rs",
            unrun_branch.replace("super::super::", "super::"),
        ),
        (
            "crates/domain/src/below.rs",
            "\n#[cfg(test)]\nmod tests;\n",
            "crates/domain/src/below/tests.rs",
            String::from(unrun_branch),
        ),
    ] {
        let path = directory.join(source);
        let original = fs::read_to_string(&path).expect("example source");
        fs::write(&path, format!("{original}{declaration}")).expect("declare test module");
        write_all(&directory, &[(test_file, text.as_str())]);
    }
    generate_lockfile(&directory.join("Cargo.toml"));
    let exceptions_file = workspace_case
        .get("exceptions")
        .and_then(toml::Value::as_str)
        .expect("exceptions file");
    fs::copy(
        root.join(exceptions_file),
        directory.join("coverage-exceptions.toml"),
    )
    .expect("copy exceptions");
    let exceptions =
        load_exceptions(&directory, "coverage-exceptions.toml").expect("load example exceptions");
    let findings =
        check_workspace(&directory, &policy(&root), &exceptions).expect("measure coverage");
    let expected: BTreeSet<String> = workspace_case
        .get("expect")
        .and_then(toml::Value::as_array)
        .expect("expected findings")
        .iter()
        .map(|item| item.as_str().map(String::from).expect("finding"))
        .collect();
    assert_eq!(shown(findings), expected);
}
