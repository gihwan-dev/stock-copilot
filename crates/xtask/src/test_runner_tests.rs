use std::process::Command;

use crate::harness_workspace_tests::repository_root;

const NON_NEXTEST_RUNNERS: [&str; 4] = ["cargo test", "cargo t ", "cargo bench", "cargo-test"];

fn recipe(name: &str) -> Vec<String> {
    let output = Command::new("just")
        .args(["--show", name])
        .current_dir(repository_root())
        .output()
        .expect("just --show");
    assert!(output.status.success(), "recipe {name} missing");
    String::from_utf8(output.stdout)
        .expect("utf-8 recipe")
        .lines()
        .map(|line| String::from(line.trim()))
        .collect()
}

fn recipe_names() -> Vec<String> {
    let output = Command::new("just")
        .args(["--summary"])
        .current_dir(repository_root())
        .output()
        .expect("just --summary");
    String::from_utf8(output.stdout)
        .expect("utf-8 summary")
        .split_whitespace()
        .map(String::from)
        .collect()
}

#[test]
fn no_recipe_runs_rust_tests_outside_nextest() {
    let offending: Vec<String> = recipe_names()
        .iter()
        .flat_map(|name| recipe(name))
        .filter(|line| {
            NON_NEXTEST_RUNNERS
                .iter()
                .any(|runner| format!("{line} ").contains(runner))
        })
        .collect();
    assert!(offending.is_empty(), "{offending:?}");
}

#[test]
fn check_runs_nextest_coverage_and_test_diff() {
    let check = recipe("check-audited");
    for expected in [
        "\"{{ just_executable() }}\" check-lanes",
        "\"{{ just_executable() }}\" test-diff {{ quote(base) }}",
    ] {
        assert!(
            check.iter().any(|line| line == expected),
            "{expected}: {check:?}"
        );
    }
    let lanes = recipe("check-lanes");
    assert!(
        lanes
            .iter()
            .any(|line| line == "check-lanes: check-node-tests check-rust coverage-check"),
        "{lanes:?}"
    );
    let rust = recipe("check-rust");
    assert!(
        rust.iter()
            .any(|line| line == "cargo nextest run --workspace --locked"),
        "{rust:?}"
    );
    let position = |needle: &str| check.iter().position(|line| line.contains(needle));
    assert!(
        position("check-lanes") < position("test-diff"),
        "test-diff lists tests after they are built: {check:?}"
    );
}

#[test]
fn check_full_runs_mutation_testing_against_the_base() {
    let check_full = recipe("check-full");
    assert!(
        check_full
            .iter()
            .any(|line| line == "\"{{ just_executable() }}\" mutants-diff {{ quote(base) }}"),
        "{check_full:?}"
    );
    let mutants = recipe("mutants-diff");
    assert!(
        mutants
            .iter()
            .any(|line| line
                == "cargo run --locked --quiet --package xtask -- mutants --in-diff \"$1\""),
        "{mutants:?}"
    );
}

#[test]
fn check_refuses_to_run_without_an_explicit_base() {
    for arguments in [vec!["check"], vec!["base=", "check"]] {
        let output = Command::new("just")
            .args(&arguments)
            .current_dir(repository_root())
            .output()
            .expect("run just");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{arguments:?} ran without a base");
        assert!(
            stderr.contains("base가 필요하다"),
            "{arguments:?}: {stderr}"
        );
    }
    let check = recipe("check-audited");
    assert_eq!(
        check.get(1).map(String::as_str),
        Some("check-audited: check-node require-base check-ts"),
        "{check:?}"
    );
}

#[test]
fn check_full_does_not_repeat_nightly_mutation_testing() {
    let check_full = recipe("check-full");
    assert!(
        !check_full
            .iter()
            .any(|line| line == "\"{{ just_executable() }}\" mutants-all"),
        "{check_full:?}"
    );
}

#[test]
fn full_check_forces_property_cases_and_fast_keeps_static_guards() {
    let full = recipe("check-audited");
    assert_eq!(
        full.first().map(String::as_str),
        Some("[env(\"STOCK_COPILOT_PROPTEST_CASES\", \"4096\")]")
    );
    let fast = recipe("check-fast-static");
    for stage in ["arch-check", "source-check", "raw-types", "disable-check"] {
        assert!(fast.iter().any(|line| line.ends_with(stage)), "{stage}");
    }
    for forbidden in [
        "coverage-check",
        "check-ts",
        "cargo nextest run --workspace",
    ] {
        assert!(
            !fast.iter().any(|line| line.contains(forbidden)),
            "{forbidden}"
        );
    }
    let source = std::fs::read_to_string(repository_root().join("crates/xtask/src/fast_check.rs"))
        .expect("fast source");
    for required in [
        "commit-guard",
        "test-diff-fast",
        "disable-report",
        "hooks-installed",
    ] {
        assert!(source.contains(&format!("\"{required}\"")), "{required}");
    }
}

#[test]
fn mutation_recipes_do_not_force_full_property_counts() {
    for name in ["mutants-shard", "mutants-diff"] {
        assert!(!recipe(name).iter().any(|line| line.contains("4096")));
    }
}

#[test]
fn coverage_alone_pins_the_property_seed() {
    let coverage = recipe("coverage-check");
    assert_eq!(
        coverage.first().map(String::as_str),
        Some("[env(\"PROPTEST_RNG_SEED\", \"5\")]")
    );
    assert!(
        coverage
            .iter()
            .any(|line| line == "[env(\"STOCK_COPILOT_PROPTEST_CASES\", \"4096\")]")
    );
    for name in recipe_names() {
        if name != "coverage-check" {
            assert!(
                !recipe(&name)
                    .iter()
                    .any(|line| line.contains("PROPTEST_RNG_SEED")),
                "{name}"
            );
        }
    }
}
