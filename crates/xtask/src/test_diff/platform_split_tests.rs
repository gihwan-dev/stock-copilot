use std::collections::BTreeSet;

use cargo_metadata::MetadataCommand;

use crate::harness_workspace_tests::repository_root;

use super::{belongs_to_package, linux_excluded_crates};

#[test]
fn linux_and_macos_test_diff_packages_partition_the_workspace_exactly() {
    let root = repository_root();
    let metadata = MetadataCommand::new()
        .manifest_path(root.join("Cargo.toml"))
        .no_deps()
        .other_options(vec![String::from("--locked")])
        .exec()
        .expect("cargo metadata");
    let all_packages: BTreeSet<String> = metadata
        .workspace_packages()
        .into_iter()
        .map(|package| package.name.to_string())
        .collect();
    let macos_packages = linux_excluded_crates(&root).expect("linux exclusions");
    assert!(!macos_packages.is_empty());
    assert!(macos_packages.is_subset(&all_packages));
    let linux_packages: BTreeSet<String> =
        all_packages.difference(&macos_packages).cloned().collect();
    assert!(!linux_packages.is_empty());
    assert!(linux_packages.is_disjoint(&macos_packages));
    let union: BTreeSet<String> = linux_packages.union(&macos_packages).cloned().collect();
    assert_eq!(union, all_packages);
    for package in &all_packages {
        let test_id = format!("{package} tests::sample");
        let in_macos = macos_packages
            .iter()
            .any(|excluded| belongs_to_package(&test_id, excluded));
        let in_linux = linux_packages
            .iter()
            .any(|included| belongs_to_package(&test_id, included));
        assert_ne!(in_macos, in_linux, "{package}");
    }
}

#[test]
fn macos_unified_packages_cover_excluded_crates_and_cache_anchors() {
    let root = repository_root();
    let excluded = linux_excluded_crates(&root).expect("linux exclusions");
    let unified: BTreeSet<String> = super::macos_unified_packages(&root)
        .expect("macos unified packages")
        .into_iter()
        .collect();
    assert!(excluded.is_subset(&unified));
    assert!(unified.contains("xtask"));
    assert!(unified.contains("domain"));
}
