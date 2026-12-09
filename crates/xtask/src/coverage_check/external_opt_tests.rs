use std::fs;

use crate::check_support::read_text;
use crate::harness_workspace_tests::{fresh_directory, repository_root};

use super::{
    COVERAGE_OPTIMIZED_EXTERNAL_PACKAGES, POLICY_FILE, coverage_cargo_config_args, parse_policy,
};

#[test]
fn coverage_external_optimization_matches_repository_external_packages_without_workspace_crates() {
    let root = repository_root();
    let policy =
        parse_policy(&read_text(&root.join(POLICY_FILE)).expect("read policy")).expect("policy");
    let args = coverage_cargo_config_args(&root);
    assert_eq!(
        args.len(),
        COVERAGE_OPTIMIZED_EXTERNAL_PACKAGES.len().saturating_mul(6)
    );
    for package in COVERAGE_OPTIMIZED_EXTERNAL_PACKAGES {
        assert!(
            args.iter()
                .any(|item| item == &format!("profile.dev.package.\"{package}\".opt-level=1")),
            "{package}"
        );
        assert!(
            args.iter().any(|item| {
                item == &format!("profile.dev.package.\"{package}\".debug-assertions=true")
            }),
            "{package}"
        );
        assert!(
            args.iter().any(|item| {
                item == &format!("profile.dev.package.\"{package}\".overflow-checks=true")
            }),
            "{package}"
        );
    }
    for workspace_package in &policy.packages {
        assert!(
            !args
                .iter()
                .any(|item| item.contains(&format!("\"{workspace_package}\""))),
            "{workspace_package}"
        );
    }
}

#[test]
fn coverage_external_optimization_skips_local_multi_version_and_missing_lockfile_packages() {
    let root = repository_root();
    let synthetic = fresh_directory(&root, "coverage-external-opt-filter");
    fs::write(
        synthetic.join("Cargo.lock"),
        concat!(
            "version = 4\n\n",
            "[[package]]\n",
            "name = \"rust_decimal\"\n",
            "version = \"1.43.0\"\n",
            "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n",
            "[[package]]\n",
            "name = \"time\"\n",
            "version = \"0.3.55\"\n\n",
            "[[package]]\n",
            "name = \"proptest\"\n",
            "version = \"1.11.0\"\n",
            "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n",
            "[[package]]\n",
            "name = \"proptest\"\n",
            "version = \"1.12.0\"\n",
            "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
        ),
    )
    .expect("write lock");
    assert_eq!(
        coverage_cargo_config_args(&synthetic),
        vec![
            String::from("--config"),
            String::from("profile.dev.package.\"rust_decimal\".opt-level=1"),
            String::from("--config"),
            String::from("profile.dev.package.\"rust_decimal\".debug-assertions=true"),
            String::from("--config"),
            String::from("profile.dev.package.\"rust_decimal\".overflow-checks=true"),
        ]
    );
    let missing = fresh_directory(&root, "coverage-external-opt-missing");
    assert_eq!(coverage_cargo_config_args(&missing), Vec::<String>::new());
}
