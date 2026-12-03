use std::path::{Component, Path, PathBuf};

use syn::{Attribute, Item};

use crate::check_support::read_text;

const TEST_DIRECTORIES: [&str; 3] = ["tests", "examples", "benches"];
const TEST_FILE: &str = "tests.rs";
const TEST_SUFFIX: &str = "tests.rs";
const TEST_SEPARATORS: [char; 2] = ['_', '-'];
const MODULE_FILE: &str = "mod.rs";
const ROOT_FILES: [&str; 2] = ["lib.rs", "main.rs"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceRole {
    Product,
    Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReportScope {
    Reported,
    DroppedAsTest,
}

fn test_file_name(name: &str) -> ReportScope {
    let stem_valid = name
        .strip_suffix(TEST_SUFFIX)
        .and_then(|rest| rest.strip_suffix(TEST_SEPARATORS))
        .is_some_and(|stem| {
            !stem.is_empty()
                && stem.chars().all(|letter| {
                    letter.is_ascii_alphanumeric() || TEST_SEPARATORS.contains(&letter)
                })
        });
    if name == TEST_FILE || stem_valid {
        ReportScope::DroppedAsTest
    } else {
        ReportScope::Reported
    }
}

pub(crate) fn llvm_cov_scope(relative: &Path) -> ReportScope {
    let components: Vec<&str> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => part.to_str(),
            Component::Prefix(_)
            | Component::RootDir
            | Component::CurDir
            | Component::ParentDir => None,
        })
        .collect();
    let Some((file, directories)) = components.split_last() else {
        return ReportScope::Reported;
    };
    if directories
        .iter()
        .any(|directory| TEST_DIRECTORIES.contains(directory))
    {
        return ReportScope::DroppedAsTest;
    }
    test_file_name(file)
}

fn cfg_test(attribute: &Attribute) -> Option<()> {
    (attribute.path().is_ident("cfg")
        && attribute
            .parse_args::<syn::Ident>()
            .is_ok_and(|predicate| predicate == "test"))
    .then_some(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Declaration {
    Absent,
    Plain,
    TestOnly,
}

fn declaration(parent: &Path, name: &str) -> Result<Declaration, String> {
    let Ok(file) = syn::parse_file(&read_text(parent)?) else {
        return Ok(Declaration::Absent);
    };
    let mut found = Declaration::Absent;
    for item in &file.items {
        if let Item::Mod(module) = item
            && module.content.is_none()
            && module.ident == name
        {
            found = if module.attrs.iter().find_map(cfg_test).is_some() {
                Declaration::TestOnly
            } else {
                Declaration::Plain
            };
            break;
        }
    }
    Ok(found)
}

fn module_owner(file: &Path) -> Option<(String, PathBuf)> {
    let name = file.file_name()?.to_str()?;
    if ROOT_FILES.contains(&name) {
        return None;
    }
    let directory = file.parent()?;
    if name == MODULE_FILE {
        let module = directory.file_name()?.to_str()?;
        Some((String::from(module), directory.parent()?.to_path_buf()))
    } else {
        let module = name.strip_suffix(".rs")?;
        Some((String::from(module), directory.to_path_buf()))
    }
}

fn parent_files(directory: &Path) -> Vec<PathBuf> {
    let mut candidates = vec![directory.join(MODULE_FILE)];
    candidates.extend(ROOT_FILES.iter().map(|root| directory.join(root)));
    if let (Some(above), Some(name)) = (directory.parent(), directory.file_name()) {
        let mut sibling = name.to_os_string();
        sibling.push(".rs");
        candidates.push(above.join(sibling));
    }
    candidates
        .into_iter()
        .filter(|candidate| candidate.is_file())
        .collect()
}

fn compiled_only_for_tests(file: &Path) -> Result<SourceRole, String> {
    let Some((module, directory)) = module_owner(file) else {
        return Ok(SourceRole::Product);
    };
    for parent in parent_files(&directory) {
        match declaration(&parent, &module)? {
            Declaration::TestOnly => return Ok(SourceRole::Test),
            Declaration::Plain => {
                if compiled_only_for_tests(&parent)? == SourceRole::Test {
                    return Ok(SourceRole::Test);
                }
            }
            Declaration::Absent => {}
        }
    }
    Ok(SourceRole::Product)
}

pub(crate) fn source_role(workspace: &Path, file: &Path) -> Result<SourceRole, String> {
    match file.strip_prefix(workspace).map(llvm_cov_scope) {
        Ok(ReportScope::DroppedAsTest) => compiled_only_for_tests(file),
        Ok(ReportScope::Reported) | Err(_) => Ok(SourceRole::Product),
    }
}
