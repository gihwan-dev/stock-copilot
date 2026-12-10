use super::crates::{Root, crate_roots};
use super::modules::{Scan, Walker};
use super::{
    Files, Rule, compare_files, compare_scans, diff_source_paths, is_test_diff_path,
    parallel_walk_roots, parallel_walk_roots_with, scan, scan_current_with_reuse, sources,
    try_compare_files, try_scan, unreachable_findings_from_texts,
};
use crate::check_support::Finding;
use std::collections::BTreeSet;

fn serial_scan(files: &Files) -> Scan {
    let texts = sources(files);
    let mut combined = Scan::default();
    for root in crate_roots(files) {
        Walker {
            sources: &texts,
            binary: root.binary,
            scan: &mut combined,
        }
        .walk_root(&root.file);
    }
    combined
}

fn serial_compare(base: &Files, current: &Files) -> (BTreeSet<Finding<Rule>>, Scan) {
    let before = serial_scan(base);
    let now = serial_scan(current);
    let current_texts = sources(current);
    let findings = compare_scans(
        &before,
        &now,
        unreachable_findings_from_texts(&current_texts, &now),
    );
    (findings, before)
}

fn fixture(entries: &[(&str, &str)]) -> Files {
    entries
        .iter()
        .map(|(path, body)| (String::from(*path), body.as_bytes().to_vec()))
        .collect()
}

fn assert_scan_fields_equal(actual: &Scan, expected: &Scan) {
    assert_eq!(actual.tests, expected.tests);
    assert_eq!(actual.test_identifiers, expected.test_identifiers);
    assert_eq!(actual.support_identifiers, expected.support_identifiers);
    assert_eq!(actual.test_calls, expected.test_calls);
    assert_eq!(actual.support_calls, expected.support_calls);
    assert_eq!(actual.test_locals, expected.test_locals);
    assert_eq!(actual.support_locals, expected.support_locals);
    assert_eq!(actual.support_sites, expected.support_sites);
    assert_eq!(actual.module_files, expected.module_files);
    assert_eq!(actual.modules, expected.modules);
    assert_eq!(actual.reached, expected.reached);
    assert_eq!(actual, expected);
}

fn sample_base() -> Files {
    fixture(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n",
        ),
        ("crates/alpha/Cargo.toml", "[package]\nname = \"alpha\"\n"),
        (
            "crates/alpha/src/lib.rs",
            "#[cfg(test)]\nmod tests {\n    fn seed() -> i32 { 1 }\n    fn helper() -> i32 { seed() }\n    #[test]\n    fn kept() { assert_eq!(helper(), 1); }\n}\n",
        ),
        ("crates/beta/Cargo.toml", "[package]\nname = \"beta\"\n"),
        (
            "crates/beta/src/lib.rs",
            "mod sub;\n#[cfg(test)]\nmod tests {\n    fn beta_seed() -> i32 { 2 }\n    fn beta_helper() -> i32 { beta_seed() }\n    #[test]\n    fn intact() { assert_eq!(beta_helper(), 2); }\n}\n",
        ),
        (
            "crates/beta/src/sub.rs",
            "#[cfg(test)]\nmod tests {\n    fn sub_seed() -> i32 { 3 }\n    fn sub_helper() -> i32 { sub_seed() }\n    #[test]\n    fn sub_case() { assert_eq!(sub_helper(), 3); }\n}\n",
        ),
    ])
}

#[test]
fn compare_files_matches_serial_full_scan_for_unchanged_modified_added_and_unreachable() {
    let base = sample_base();
    let base_serial = serial_scan(&base);
    assert!(!base_serial.support_calls.is_empty());
    assert!(!base_serial.reached.is_empty());
    assert_scan_fields_equal(&try_scan(&base).expect("parallel scan"), &base_serial);
    assert_scan_fields_equal(&scan(&base), &base_serial);
    assert_eq!(
        try_compare_files(&base, &base).expect("unchanged compare"),
        serial_compare(&base, &base)
    );
    assert_eq!(compare_files(&base, &base), serial_compare(&base, &base));

    let mut modified = base.clone();
    modified.insert(
        String::from("crates/beta/src/sub.rs"),
        b"#[cfg(test)]\nmod tests {\n    fn sub_seed() -> i32 { 4 }\n    fn sub_helper() -> i32 { sub_seed() }\n    #[test]\n    fn sub_case() { assert_eq!(sub_helper(), 4); }\n}\n"
            .to_vec(),
    );
    let base_texts = sources(&base);
    let modified_texts = sources(&modified);
    let base_roots = crate_roots(&base);
    let modified_roots = crate_roots(&modified);
    let base_parts = parallel_walk_roots(&base_texts, &base_roots).expect("base parts");
    let diff = diff_source_paths(&base_texts, &modified_texts);
    let reused_now = scan_current_with_reuse(
        &base_roots,
        &base_parts,
        &modified_texts,
        &modified_roots,
        &diff,
    )
    .expect("reused scan");
    assert_scan_fields_equal(&reused_now, &serial_scan(&modified));
    assert_eq!(
        try_compare_files(&base, &modified).expect("modified compare"),
        serial_compare(&base, &modified)
    );
}

#[test]
fn compare_files_matches_serial_full_scan_for_added_orphan_and_late_mod() {
    let base = sample_base();
    let mut with_added_orphan = base.clone();
    with_added_orphan.insert(
        String::from("crates/alpha/src/orphan.rs"),
        b"#[test]\nfn unreached_case() { assert!(true); }\n".to_vec(),
    );
    assert_eq!(
        try_compare_files(&base, &with_added_orphan).expect("orphan compare"),
        serial_compare(&base, &with_added_orphan)
    );

    let mut base_with_missing_mod = base;
    base_with_missing_mod.insert(
        String::from("crates/alpha/src/lib.rs"),
        b"mod late;\n#[cfg(test)]\nmod tests {\n    fn seed() -> i32 { 1 }\n    fn helper() -> i32 { seed() }\n    #[test]\n    fn kept() { assert_eq!(helper(), 1); }\n}\n"
            .to_vec(),
    );
    let mut current_with_late_mod = base_with_missing_mod.clone();
    current_with_late_mod.insert(
        String::from("crates/alpha/src/late.rs"),
        b"#[test]\nfn late_case() { assert_eq!(9, 9); }\n".to_vec(),
    );
    assert_scan_fields_equal(
        &try_scan(&current_with_late_mod).expect("late mod scan"),
        &serial_scan(&current_with_late_mod),
    );
    assert_eq!(
        try_compare_files(&base_with_missing_mod, &current_with_late_mod)
            .expect("late mod compare"),
        serial_compare(&base_with_missing_mod, &current_with_late_mod)
    );
}

#[test]
fn parallel_walk_roots_fails_closed_when_a_worker_panics() {
    let roots = vec![
        Root {
            binary: String::from("alpha"),
            file: String::from("crates/alpha/src/lib.rs"),
        },
        Root {
            binary: String::from("beta"),
            file: String::from("crates/beta/src/lib.rs"),
        },
        Root {
            binary: String::from("gamma"),
            file: String::from("crates/gamma/src/lib.rs"),
        },
    ];
    let outcome = parallel_walk_roots_with(&roots, |root| {
        if root.binary == "beta" {
            std::panic::resume_unwind(Box::new("simulated worker panic"));
        }
        Scan::default()
    });
    assert!(
        outcome.is_err(),
        "워커 패닉은 반드시 Err로 닫힌 실패해야 한다"
    );
}

#[test]
fn test_diff_path_filter_keeps_sources_manifests_and_approvals_only() {
    for kept in [
        "Cargo.toml",
        "crates/domain/Cargo.toml",
        "apps/desktop/src-tauri/src/main.rs",
        "harness/test-diff/approvals.toml",
        "harness/test-diff/bundles/H-1.toml",
    ] {
        assert!(is_test_diff_path(kept), "{kept}");
    }
    for skipped in [
        "Cargo.lock",
        "pnpm-lock.yaml",
        "docs/design.md",
        "design/fonts/IBMPlexSansKR-Regular.woff2",
        "harness/sqlcipher/debug.rs",
        "apps/desktop/src/App.tsx",
    ] {
        assert!(!is_test_diff_path(skipped), "{skipped}");
    }
}
