use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use cargo_metadata::MetadataCommand;

use crate::harness_workspace_tests::{fresh_directory, repository_root};

use super::source_role::{SourceRole, manifest_roots, source_role};

const DOMAIN_MANIFEST: &str =
    "[package]\nname = \"domain\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";

fn manifest(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{extra}")
}

fn write_all(directory: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let target = directory.join(path);
        fs::create_dir_all(target.parent().expect("parent")).expect("create directory");
        fs::write(target, text).expect("write source");
    }
}

fn assert_roles(directory: &Path, expected: &[(&str, SourceRole)]) {
    for (path, role) in expected {
        assert_eq!(
            source_role(directory, &directory.join(path)).expect("source role"),
            *role,
            "{path}"
        );
    }
}

#[test]
fn module_parents_count_beside_crate_roots_in_the_same_folder() {
    let directory = fresh_directory(&repository_root(), "coverage-root-folder-parents");
    let extra = "\n[[bin]]\nname = \"cli\"\npath = \"src/tools/cli.rs\"\n\n[[bin]]\nname = \"run\"\npath = \"src/pair/run.rs\"\n";
    write_all(
        &directory,
        &[
            ("crates/domain/Cargo.toml", &manifest("domain", extra)),
            (
                "crates/domain/src/lib.rs",
                "pub mod tools;\npub mod pair;\npub fn root() {}\n",
            ),
            (
                "crates/domain/src/tools.rs",
                "pub mod fee_tests;\n#[cfg(test)]\nmod both_tests;\npub fn tools() {}\n",
            ),
            (
                "crates/domain/src/tools/cli.rs",
                "#[cfg(test)]\nmod fee_tests;\n#[cfg(test)]\nmod both_tests;\nfn main() {}\n",
            ),
            ("crates/domain/src/tools/fee_tests.rs", "pub fn fee() {}\n"),
            (
                "crates/domain/src/tools/both_tests.rs",
                "fn both_check() {}\n",
            ),
            (
                "crates/domain/src/pair.rs",
                "#[cfg(test)]\nmod pair_tests;\npub fn pair() {}\n",
            ),
            (
                "crates/domain/src/pair/mod.rs",
                "#[cfg(test)]\nmod pair_tests;\npub fn pair_inner() {}\n",
            ),
            (
                "crates/domain/src/pair/run.rs",
                "#[cfg(test)]\nmod pair_tests;\nfn main() {}\n",
            ),
            (
                "crates/domain/src/pair/pair_tests.rs",
                "pub fn pair_product() {}\n",
            ),
        ],
    );
    assert_roles(
        &directory,
        &[
            ("crates/domain/src/tools/fee_tests.rs", SourceRole::Product),
            ("crates/domain/src/pair/pair_tests.rs", SourceRole::Product),
            ("crates/domain/src/tools/both_tests.rs", SourceRole::Test),
        ],
    );
}

const TARGET_FIXTURE: &[(&str, &str)] = &[
    (
        "crates/scripted/Cargo.toml",
        "[package]\nname = \"scripted\"\nversion = \"0.1.0\"\nedition = \"2024\"\nbuild = \"src/build.rs\"\n",
    ),
    (
        "crates/scripted/src/build.rs",
        "mod gen_tests;\nfn main() {}\n",
    ),
    (
        "crates/scripted/src/lib.rs",
        "#[cfg(test)]\nmod gen_tests;\n#[cfg(test)]\nmod real_tests;\npub fn root() {}\n",
    ),
    (
        "crates/scripted/src/gen_tests.rs",
        "pub fn generated() {}\n",
    ),
    ("crates/scripted/src/real_tests.rs", "fn real_check() {}\n"),
    (
        "crates/manual/Cargo.toml",
        "[package]\nname = \"manual\"\nversion = \"0.1.0\"\nedition = \"2024\"\nautobins = false\n",
    ),
    (
        "crates/manual/src/main.rs",
        "#[cfg(test)]\nmod idle_tests;\nfn main() {}\n",
    ),
    ("crates/manual/src/lib.rs", "pub fn root() {}\n"),
    ("crates/manual/src/idle_tests.rs", "pub fn idle() {}\n"),
    (
        "crates/manual/src/bin/extra.rs",
        "#[cfg(test)]\nmod extra_tests;\nfn main() {}\n",
    ),
    (
        "crates/manual/src/bin/extra_tests.rs",
        "pub fn extra() {}\n",
    ),
    (
        "crates/named/Cargo.toml",
        "[package]\nname = \"named\"\nversion = \"0.1.0\"\nedition = \"2024\"\nautobins = false\n\n[[bin]]\nname = \"named\"\n",
    ),
    (
        "crates/named/src/main.rs",
        "#[cfg(test)]\nmod named_tests;\nfn main() {}\n",
    ),
    ("crates/named/src/lib.rs", "pub fn root() {}\n"),
    ("crates/named/src/named_tests.rs", "fn named_check() {}\n"),
    (
        "crates/checked/Cargo.toml",
        "[package]\nname = \"checked\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[[test]]\nname = \"it\"\npath = \"src/it.rs\"\n",
    ),
    ("crates/checked/src/it.rs", "mod it_tests;\n"),
    (
        "crates/checked/src/lib.rs",
        "#[cfg(test)]\nmod it_tests;\npub fn root() {}\n",
    ),
    ("crates/checked/src/it_tests.rs", "pub fn it_product() {}\n"),
    (
        "crates/unsure/Cargo.toml",
        "[package]\nname = \"unsure\"\nversion = \"0.1.0\"\nedition = \"2024\"\nautobins = \"yes\"\n",
    ),
    (
        "crates/unsure/src/lib.rs",
        "#[cfg(test)]\nmod q_tests;\npub fn root() {}\n",
    ),
    ("crates/unsure/src/q_tests.rs", "pub fn q() {}\n"),
    (
        "crates/twice/Cargo.toml",
        "[package]\nname = \"twice\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[[bin]]\nname = \"dup\"\n",
    ),
    (
        "crates/twice/src/lib.rs",
        "#[cfg(test)]\nmod w_tests;\npub fn root() {}\n",
    ),
    ("crates/twice/src/w_tests.rs", "pub fn w() {}\n"),
    ("crates/twice/src/bin/dup.rs", "fn main() {}\n"),
    ("crates/twice/src/bin/dup/main.rs", "fn main() {}\n"),
    (
        "crates/moved/Cargo.toml",
        "[package]\nname = \"moved\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[[bin]]\nname = \"moved\"\npath = \"src/tools/run.rs\"\n",
    ),
    ("crates/moved/src/lib.rs", "pub fn root() {}\n"),
    ("crates/moved/src/tools/run.rs", "fn main() {}\n"),
    (
        "crates/moved/src/main.rs",
        "#[cfg(test)]\nmod stale_tests;\nfn main() {}\n",
    ),
    ("crates/moved/src/stale_tests.rs", "pub fn stale() {}\n"),
];

#[test]
fn only_compiled_product_targets_count_as_roots() {
    let directory = fresh_directory(&repository_root(), "coverage-product-targets");
    write_all(&directory, TARGET_FIXTURE);
    assert_roles(
        &directory,
        &[
            ("crates/scripted/src/gen_tests.rs", SourceRole::Product),
            ("crates/scripted/src/real_tests.rs", SourceRole::Test),
            ("crates/manual/src/idle_tests.rs", SourceRole::Product),
            ("crates/manual/src/bin/extra_tests.rs", SourceRole::Product),
            ("crates/named/src/named_tests.rs", SourceRole::Test),
            ("crates/checked/src/it_tests.rs", SourceRole::Product),
            ("crates/unsure/src/q_tests.rs", SourceRole::Product),
            ("crates/twice/src/w_tests.rs", SourceRole::Product),
            ("crates/moved/src/stale_tests.rs", SourceRole::Product),
        ],
    );
}

fn sorted(paths: impl IntoIterator<Item = PathBuf>) -> BTreeSet<PathBuf> {
    paths.into_iter().collect()
}

#[test]
fn inferred_roots_match_cargo_metadata_targets() {
    let metadata = MetadataCommand::new()
        .no_deps()
        .other_options(vec![String::from("--locked")])
        .exec()
        .expect("cargo metadata");
    let packages = metadata.workspace_packages();
    assert_ne!(packages.len(), 0);
    for package in packages {
        let manifest = package.manifest_path.as_std_path();
        let roots =
            manifest_roots(manifest.parent().expect("package directory")).expect("package roots");
        let (other, product): (Vec<_>, Vec<_>) = package.targets.iter().partition(|target| {
            target.is_custom_build() || target.is_example() || target.is_test() || target.is_bench()
        });
        let path = |target: &&cargo_metadata::Target| target.src_path.as_std_path().to_path_buf();
        assert_eq!(
            sorted(roots.product.clone()),
            sorted(product.iter().map(path)),
            "{}",
            package.name
        );
        let known = sorted(roots.other.clone());
        for target in &other {
            assert!(
                known.contains(&path(target)),
                "{}: {}",
                package.name,
                target.name
            );
        }
    }
}

#[test]
fn item_macros_make_a_parent_declare_every_module() {
    let directory = fresh_directory(&repository_root(), "coverage-macro-parents");
    write_all(
        &directory,
        &[
            ("crates/domain/Cargo.toml", DOMAIN_MANIFEST),
            (
                "crates/domain/src/lib.rs",
                "pub mod expanded;\npub mod quiet;\npub fn root() {}\n",
            ),
            (
                "crates/domain/src/expanded.rs",
                "#[cfg(test)]\nmod mac_tests;\nsome_macro! { pub mod mac_tests; }\npub fn expanded() {}\n",
            ),
            (
                "crates/domain/src/expanded/mac_tests.rs",
                "pub fn mac() {}\n",
            ),
            (
                "crates/domain/src/quiet.rs",
                "#[cfg(test)]\nmod body_tests;\npub fn quiet() {\n    assert!(true);\n}\n",
            ),
            (
                "crates/domain/src/quiet/body_tests.rs",
                "fn body_check() {}\n",
            ),
        ],
    );
    assert_roles(
        &directory,
        &[
            (
                "crates/domain/src/expanded/mac_tests.rs",
                SourceRole::Product,
            ),
            ("crates/domain/src/quiet/body_tests.rs", SourceRole::Test),
        ],
    );
}

#[test]
fn path_attributes_that_may_reach_a_file_make_it_product() {
    let directory = fresh_directory(&repository_root(), "coverage-path-parents");
    write_all(
        &directory,
        &[
            ("crates/domain/Cargo.toml", DOMAIN_MANIFEST),
            (
                "crates/domain/src/lib.rs",
                "pub mod pathy;\npub mod guarded;\npub mod nested;\npub mod distant;\npub fn root() {}\n",
            ),
            (
                "crates/domain/src/pathy.rs",
                "#[cfg(test)]\nmod fee_tests;\n#[path = \"pathy/fee_tests.rs\"]\npub mod fee;\npub fn pathy() {}\n",
            ),
            ("crates/domain/src/pathy/fee_tests.rs", "pub fn fee() {}\n"),
            (
                "crates/domain/src/guarded.rs",
                "#[cfg(test)]\nmod cond_tests;\n#[cfg_attr(not(test), path = \"guarded/cond_tests.rs\")]\npub mod cond;\npub fn guarded() {}\n",
            ),
            (
                "crates/domain/src/guarded/cond_tests.rs",
                "pub fn cond() {}\n",
            ),
            (
                "crates/domain/src/nested.rs",
                "#[cfg(test)]\nmod deep_tests;\npub mod inner {\n    #[path = \"../nested/deep_tests.rs\"]\n    pub mod deep;\n}\npub fn nested() {}\n",
            ),
            (
                "crates/domain/src/nested/deep_tests.rs",
                "pub fn deep() {}\n",
            ),
            (
                "crates/domain/src/distant.rs",
                "#[cfg(test)]\nmod far_tests;\n#[path = \"elsewhere.rs\"]\npub mod other;\npub fn distant() {}\n",
            ),
            (
                "crates/domain/src/distant/far_tests.rs",
                "fn far_check() {}\n",
            ),
        ],
    );
    assert_roles(
        &directory,
        &[
            ("crates/domain/src/pathy/fee_tests.rs", SourceRole::Product),
            (
                "crates/domain/src/guarded/cond_tests.rs",
                SourceRole::Product,
            ),
            (
                "crates/domain/src/nested/deep_tests.rs",
                SourceRole::Product,
            ),
            ("crates/domain/src/distant/far_tests.rs", SourceRole::Test),
        ],
    );
}

#[test]
fn only_a_single_exact_cfg_test_marks_a_declaration_test_only() {
    let directory = fresh_directory(&repository_root(), "coverage-cfg-forms");
    write_all(
        &directory,
        &[
            ("crates/domain/Cargo.toml", DOMAIN_MANIFEST),
            (
                "crates/domain/src/lib.rs",
                "#[cfg(any(test, feature = \"sim\"))]\nmod sim_tests;\n#[cfg(any(test))]\nmod lone_tests;\n#[cfg(all(test, feature = \"sim\"))]\nmod all_tests;\n#[cfg(not(not(test)))]\nmod twice_tests;\n#[cfg(test)]\n#[cfg(feature = \"sim\")]\nmod paired_tests;\n#[cfg(test)]\nmod real_tests;\npub fn root() {}\n",
            ),
            ("crates/domain/src/sim_tests.rs", "pub fn sim() {}\n"),
            ("crates/domain/src/lone_tests.rs", "pub fn lone() {}\n"),
            ("crates/domain/src/all_tests.rs", "pub fn all() {}\n"),
            ("crates/domain/src/twice_tests.rs", "pub fn twice() {}\n"),
            ("crates/domain/src/paired_tests.rs", "pub fn paired() {}\n"),
            ("crates/domain/src/real_tests.rs", "fn real_check() {}\n"),
        ],
    );
    assert_roles(
        &directory,
        &[
            ("crates/domain/src/sim_tests.rs", SourceRole::Product),
            ("crates/domain/src/lone_tests.rs", SourceRole::Product),
            ("crates/domain/src/all_tests.rs", SourceRole::Product),
            ("crates/domain/src/twice_tests.rs", SourceRole::Product),
            ("crates/domain/src/paired_tests.rs", SourceRole::Product),
            ("crates/domain/src/real_tests.rs", SourceRole::Test),
        ],
    );
}
