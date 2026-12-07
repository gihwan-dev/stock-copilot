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
    let excluded = linux_excluded_crates(&root).expect("linux exclusions");
    let test_packages = super::linux_excluded_test_packages(&root).expect("linux test exclusions");
    let anchors: BTreeSet<String> = super::MACOS_CACHE_ANCHOR_PACKAGES
        .into_iter()
        .map(String::from)
        .collect();
    assert!(!excluded.contains(super::XTASK_PACKAGE));
    assert_eq!(anchors, BTreeSet::from([String::from("domain")]));
    assert!(anchors.is_subset(&all_packages));
    let unified: BTreeSet<String> = super::macos_unified_packages(&root)
        .expect("macos unified packages")
        .into_iter()
        .collect();
    let expected: BTreeSet<String> = excluded
        .iter()
        .chain(test_packages.iter())
        .chain(anchors.iter())
        .cloned()
        .collect();
    assert_eq!(unified, expected);
    assert!(unified.is_subset(&all_packages));
}

#[test]
fn platform_list_plans_filter_to_present_workspace_members_and_guard_xtask() {
    let set = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| String::from(*name)).collect()
    };
    let unified = vec![
        String::from("domain"),
        String::from("store-sqlite"),
        String::from("src-tauri"),
        String::from("xtask"),
    ];
    let fixture_members = set(&["domain", "store-sqlite"]);
    let excluded = set(&["store-sqlite", "src-tauri"]);
    let fixture_linux = super::linux_list_plan(&fixture_members, &excluded);
    assert_eq!(
        fixture_linux,
        super::LinuxListPlan {
            excluded_for_workspace: vec![String::from("store-sqlite")],
            run_workspace: true,
            run_xtask: false,
        }
    );
    assert_eq!(
        super::macos_list_packages(&fixture_members, &excluded, &unified),
        vec![String::from("domain"), String::from("store-sqlite")]
    );
    let linux_only_members = set(&["domain"]);
    assert_eq!(
        super::macos_list_packages(&linux_only_members, &excluded, &unified),
        Vec::<String>::new()
    );
    let excluded_with_xtask = set(&["store-sqlite", "xtask"]);
    let members_with_xtask = set(&["domain", "store-sqlite", "xtask"]);
    let guarded = super::linux_list_plan(&members_with_xtask, &excluded_with_xtask);
    assert_eq!(
        guarded,
        super::LinuxListPlan {
            excluded_for_workspace: vec![String::from("store-sqlite"), String::from("xtask")],
            run_workspace: true,
            run_xtask: false,
        }
    );
    let full_linux = super::linux_list_plan(&members_with_xtask, &excluded);
    assert_eq!(
        full_linux,
        super::LinuxListPlan {
            excluded_for_workspace: vec![String::from("store-sqlite"), String::from("xtask")],
            run_workspace: true,
            run_xtask: true,
        }
    );
    let only_xtask = set(&["xtask"]);
    let xtask_only_plan = super::linux_list_plan(&only_xtask, &excluded);
    assert_eq!(
        xtask_only_plan,
        super::LinuxListPlan {
            excluded_for_workspace: vec![String::from("xtask")],
            run_workspace: false,
            run_xtask: true,
        }
    );
}
