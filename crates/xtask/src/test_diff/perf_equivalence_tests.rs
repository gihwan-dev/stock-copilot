use super::{Files, Rule, compare_files, is_test_diff_path, scan, unreachable_findings_from_texts};
use crate::check_support::Finding;
use std::collections::BTreeSet;

fn serial_compare(base: &Files, current: &Files) -> (BTreeSet<Finding<Rule>>, super::Scan) {
    let before = scan(base);
    let now = scan(current);
    let current_texts = super::sources(current);
    let findings = super::compare_scans(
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

#[test]
fn compare_files_matches_serial_full_scan_for_unchanged_modified_added_and_unreachable() {
    let base = fixture(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n",
        ),
        ("crates/alpha/Cargo.toml", "[package]\nname = \"alpha\"\n"),
        (
            "crates/alpha/src/lib.rs",
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn kept() { assert_eq!(1, 1); }\n}\n",
        ),
        ("crates/beta/Cargo.toml", "[package]\nname = \"beta\"\n"),
        (
            "crates/beta/src/lib.rs",
            "mod sub;\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn intact() { assert_eq!(2, 2); }\n}\n",
        ),
        (
            "crates/beta/src/sub.rs",
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn sub_case() { assert_eq!(3, 3); }\n}\n",
        ),
    ]);
    assert_eq!(compare_files(&base, &base), serial_compare(&base, &base));

    let mut modified = base.clone();
    modified.insert(
        String::from("crates/beta/src/sub.rs"),
        b"#[cfg(test)]\nmod tests {\n    #[test]\n    fn sub_case() { assert_eq!(3, 4); }\n}\n"
            .to_vec(),
    );
    assert_eq!(
        compare_files(&base, &modified),
        serial_compare(&base, &modified)
    );

    let mut with_added_orphan = base.clone();
    with_added_orphan.insert(
        String::from("crates/alpha/src/orphan.rs"),
        b"#[test]\nfn unreached_case() { assert!(true); }\n".to_vec(),
    );
    assert_eq!(
        compare_files(&base, &with_added_orphan),
        serial_compare(&base, &with_added_orphan)
    );

    let mut base_with_missing_mod = base;
    base_with_missing_mod.insert(
        String::from("crates/alpha/src/lib.rs"),
        b"mod late;\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn kept() { assert_eq!(1, 1); }\n}\n"
            .to_vec(),
    );
    let mut current_with_late_mod = base_with_missing_mod.clone();
    current_with_late_mod.insert(
        String::from("crates/alpha/src/late.rs"),
        b"#[test]\nfn late_case() { assert_eq!(9, 9); }\n".to_vec(),
    );
    assert_eq!(
        compare_files(&base_with_missing_mod, &current_with_late_mod),
        serial_compare(&base_with_missing_mod, &current_with_late_mod)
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
