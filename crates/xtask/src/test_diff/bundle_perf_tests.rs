use super::{
    Files, RootScans, RootWalkCache, parse_selected_arguments, try_compare_files_with_roots,
};
use std::collections::BTreeSet;

fn fixture(entries: &[(&str, &str)]) -> Files {
    entries
        .iter()
        .map(|(path, body)| (String::from(*path), body.as_bytes().to_vec()))
        .collect()
}

fn multi_crate_base() -> Files {
    fixture(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n",
        ),
        ("crates/alpha/Cargo.toml", "[package]\nname = \"alpha\"\n"),
        (
            "crates/alpha/src/lib.rs",
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn alpha_case() { assert_eq!(1, 1); }\n}\n",
        ),
        ("crates/beta/Cargo.toml", "[package]\nname = \"beta\"\n"),
        (
            "crates/beta/src/lib.rs",
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn beta_case() { assert_eq!(2, 2); }\n}\n",
        ),
    ])
}

#[test]
fn root_scans_cached_matches_uncached_for_subset_reuse() {
    let base = multi_crate_base();
    let alpha_path = String::from("crates/alpha/src/lib.rs");
    let beta_path = String::from("crates/beta/src/lib.rs");
    let alpha_modified =
        b"#[cfg(test)]\nmod tests {\n    #[test]\n    fn alpha_case() { assert_eq!(1, 9); }\n}\n"
            .to_vec();
    let beta_modified =
        b"#[cfg(test)]\nmod tests {\n    #[test]\n    fn beta_case() { assert_eq!(2, 8); }\n}\n"
            .to_vec();
    let mut current = base.clone();
    current.insert(alpha_path.clone(), alpha_modified.clone());
    current.insert(beta_path.clone(), beta_modified.clone());
    let (direct_findings, reused_scans) =
        try_compare_files_with_roots(&base, &current).expect("compare with roots");
    let fresh_scans = RootScans::new(&base);
    let mut substituted = Files::new();
    substituted.insert(alpha_path, alpha_modified);
    substituted.insert(beta_path.clone(), beta_modified);
    let empty_deleted = BTreeSet::new();
    let mut cache = RootWalkCache::new();
    let both_cached = reused_scans.compare_changes_cached(&substituted, &empty_deleted, &mut cache);
    assert_eq!(both_cached, direct_findings);
    assert_eq!(
        both_cached,
        fresh_scans.compare_changes(&substituted, &empty_deleted)
    );
    assert_eq!(cache.len(), 2);

    let mut only_alpha = substituted;
    only_alpha.remove(&beta_path);
    let alpha_cached = reused_scans.compare_changes_cached(&only_alpha, &empty_deleted, &mut cache);
    assert_eq!(
        alpha_cached,
        fresh_scans.compare_changes(&only_alpha, &empty_deleted)
    );
    assert_eq!(cache.len(), 2);
}

#[test]
fn root_scans_cached_distinguishes_changed_bytes_and_deletions() {
    let base = multi_crate_base();
    let alpha_path = String::from("crates/alpha/src/lib.rs");
    let beta_path = String::from("crates/beta/src/lib.rs");
    let reused_scans = RootScans::new(&base);
    let empty_deleted = BTreeSet::new();
    let mut cache = RootWalkCache::new();

    let mut alpha_v1 = Files::new();
    alpha_v1.insert(
        alpha_path.clone(),
        b"#[cfg(test)]\nmod tests {\n    #[test]\n    fn alpha_case() { assert_eq!(1, 9); }\n}\n"
            .to_vec(),
    );
    assert_eq!(
        reused_scans
            .compare_changes_cached(&alpha_v1, &empty_deleted, &mut cache)
            .len(),
        1
    );
    assert_eq!(cache.len(), 1);

    let mut alpha_v2 = Files::new();
    alpha_v2.insert(
        alpha_path,
        b"#[cfg(test)]\nmod tests {\n    #[test]\n    fn alpha_case() { assert_eq!(1, 1); }\n}\n"
            .to_vec(),
    );
    assert!(
        reused_scans
            .compare_changes_cached(&alpha_v2, &empty_deleted, &mut cache)
            .is_empty()
    );
    assert_eq!(cache.len(), 2);

    let mut deleted = BTreeSet::new();
    deleted.insert(beta_path);
    assert_eq!(
        reused_scans.compare_changes_cached(&Files::new(), &deleted, &mut cache),
        reused_scans.compare_changes(&Files::new(), &deleted)
    );
}

#[test]
fn parse_selected_arguments_splits_packages_and_cargo_config_pairs() {
    let args: Vec<String> = [
        "src-tauri",
        "--config",
        "profile.dev.package.rusqlite.opt-level=2",
        "store-sqlite",
        "--config",
        "profile.dev.package.libsqlite3-sys.opt-level=2",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let (packages, config) = parse_selected_arguments(&args).expect("parse selected args");
    assert_eq!(packages, vec!["src-tauri", "store-sqlite"]);
    assert_eq!(
        config,
        vec![
            "profile.dev.package.rusqlite.opt-level=2",
            "profile.dev.package.libsqlite3-sys.opt-level=2",
        ]
    );
    let missing_value = vec![String::from("src-tauri"), String::from("--config")];
    let error = parse_selected_arguments(&missing_value).expect_err("missing --config value");
    assert!(error.contains("--config"));
}
