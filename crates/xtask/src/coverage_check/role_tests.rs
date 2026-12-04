use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::check_support::read_text;
use crate::harness_workspace_tests::{fresh_directory, repository_root};

use super::lcov::parse_lcov;
use super::regions::Regions;
use super::{POLICY_FILE, Policy, parse_policy, region_findings, unmeasured_findings};

const DOMAIN_MANIFEST: &str =
    "[package]\nname = \"domain\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
const EXECUTION_MANIFEST: &str = "[package]\nname = \"order-execution\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\npath = \"src/core.rs\"\n";

const PARENT_FIXTURE: &[(&str, &str)] = &[
    ("crates/domain/Cargo.toml", DOMAIN_MANIFEST),
    (
        "crates/domain/src/lib.rs",
        "pub mod fund_tests;\n#[cfg(test)]\nmod both_tests;\npub mod alpha;\npub mod gamma;\npub mod epsilon;\n#[cfg(test)]\nmod dup_tests;\n#[cfg(not(test))]\npub mod dup_tests;\n#[cfg(test)]\n#[path = \"elsewhere.rs\"]\nmod moved_tests;\npub fn root() {}\n",
    ),
    (
        "crates/domain/src/main.rs",
        "#[cfg(test)]\nmod fund_tests;\n#[cfg(test)]\nmod both_tests;\nfn main() {}\n",
    ),
    ("crates/domain/src/fund_tests.rs", "pub fn fund() {}\n"),
    ("crates/domain/src/both_tests.rs", "fn both_check() {}\n"),
    (
        "crates/domain/src/alpha.rs",
        "pub mod beta_tests;\nmod main;\n#[cfg(test)]\nmod kept_tests;\npub fn alpha() {}\n",
    ),
    (
        "crates/domain/src/alpha/main.rs",
        "#[cfg(test)]\nmod beta_tests;\n#[cfg(test)]\nmod omega_tests;\npub fn inner_main() {}\n",
    ),
    (
        "crates/domain/src/alpha/beta_tests.rs",
        "pub fn beta() {}\n",
    ),
    (
        "crates/domain/src/alpha/omega_tests.rs",
        "pub fn omega() {}\n",
    ),
    (
        "crates/domain/src/alpha/kept_tests.rs",
        "fn kept_check() {}\n",
    ),
    (
        "crates/domain/src/gamma.rs",
        "pub mod lib;\npub mod delta_tests;\npub fn gamma() {}\n",
    ),
    (
        "crates/domain/src/gamma/lib.rs",
        "#[cfg(test)]\nmod delta_tests;\npub fn inner_lib() {}\n",
    ),
    (
        "crates/domain/src/gamma/delta_tests.rs",
        "pub fn delta() {}\n",
    ),
    (
        "crates/domain/src/epsilon.rs",
        "#[cfg(test)]\nmod eta_tests;\npub fn epsilon() {}\n",
    ),
    (
        "crates/domain/src/epsilon/mod.rs",
        "#[cfg(test)]\nmod eta_tests;\npub fn epsilon_inner() {}\n",
    ),
    (
        "crates/domain/src/epsilon/eta_tests.rs",
        "pub fn eta() {}\n",
    ),
    (
        "crates/domain/src/orphan.rs",
        "#[cfg(test)]\nmod theta_tests;\npub fn orphan() {}\n",
    ),
    (
        "crates/domain/src/orphan/theta_tests.rs",
        "pub fn theta() {}\n",
    ),
    ("crates/domain/src/dup_tests.rs", "pub fn dup() {}\n"),
    ("crates/domain/src/moved_tests.rs", "pub fn moved() {}\n"),
    ("crates/order-execution/Cargo.toml", EXECUTION_MANIFEST),
    (
        "crates/order-execution/src/core.rs",
        "#[cfg(test)]\nmod core_tests;\npub fn core() {}\n",
    ),
    (
        "crates/order-execution/src/core_tests.rs",
        "fn core_check() {}\n",
    ),
    (
        "crates/order-execution/src/lib.rs",
        "#[cfg(test)]\nmod stray_tests;\npub fn stray() {}\n",
    ),
    (
        "crates/order-execution/src/stray_tests.rs",
        "pub fn stray_product() {}\n",
    ),
];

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
fn test_files_need_every_real_parent_to_declare_them_for_tests() {
    let root = repository_root();
    let directory = fresh_directory(&root, "coverage-test-parents");
    write_all(&directory, PARENT_FIXTURE);
    let findings =
        unmeasured_findings(&directory, &policy(&root), &BTreeMap::new()).expect("policy files");
    let expected: BTreeSet<String> = [
        "domain/src/lib.rs",
        "domain/src/main.rs",
        "domain/src/fund_tests.rs",
        "domain/src/alpha.rs",
        "domain/src/alpha/main.rs",
        "domain/src/alpha/beta_tests.rs",
        "domain/src/alpha/omega_tests.rs",
        "domain/src/gamma.rs",
        "domain/src/gamma/lib.rs",
        "domain/src/gamma/delta_tests.rs",
        "domain/src/epsilon.rs",
        "domain/src/epsilon/mod.rs",
        "domain/src/epsilon/eta_tests.rs",
        "domain/src/orphan.rs",
        "domain/src/orphan/theta_tests.rs",
        "domain/src/dup_tests.rs",
        "domain/src/moved_tests.rs",
        "order-execution/src/core.rs",
        "order-execution/src/lib.rs",
        "order-execution/src/stray_tests.rs",
    ]
    .into_iter()
    .map(|file| format!("crates/{file}: coverage:unmeasured-file"))
    .collect();
    assert_eq!(shown(findings), expected);
}

#[test]
fn region_findings_skip_only_files_judged_as_tests() {
    let root = repository_root();
    let directory = fresh_directory(&root, "coverage-region-roles");
    write_all(
        &directory,
        &[
            ("crates/domain/Cargo.toml", DOMAIN_MANIFEST),
            (
                "crates/domain/src/lib.rs",
                "pub mod fund_tests;\n#[cfg(test)]\nmod real_tests;\npub fn root() {}\n",
            ),
            (
                "crates/domain/src/main.rs",
                "#[cfg(test)]\nmod fund_tests;\nfn main() {}\n",
            ),
            ("crates/domain/src/fund_tests.rs", "pub fn fund() {}\n"),
            ("crates/domain/src/real_tests.rs", "fn real_check() {}\n"),
        ],
    );
    let measured = "crates/domain/src/lib.rs";
    let counts = parse_lcov(
        &format!("SF:{measured}\nDA:1,1\nDA:2,1\nend_of_record\n"),
        &directory,
    );
    let missed = BTreeMap::from([((2, 5, 2, 9), false), ((1, 1, 1, 4), true)]);
    let regions: Regions = [
        measured,
        "crates/domain/src/fund_tests.rs",
        "crates/domain/src/real_tests.rs",
        "crates/domain/src/unlisted.rs",
    ]
    .into_iter()
    .map(|path| (String::from(path), missed.clone()))
    .collect();
    let findings = region_findings(
        &directory,
        &policy(&root),
        &counts,
        &regions,
        &BTreeMap::new(),
    )
    .expect("region findings");
    let expected: BTreeSet<String> = ["lib.rs", "fund_tests.rs", "unlisted.rs"]
        .into_iter()
        .map(|file| format!("crates/domain/src/{file}:2: coverage:uncovered-region"))
        .collect();
    assert_eq!(shown(findings), expected);
}
