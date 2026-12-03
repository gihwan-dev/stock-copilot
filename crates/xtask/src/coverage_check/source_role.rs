use std::fs;
use std::path::{Component, Path, PathBuf};

use syn::{Attribute, Item, ItemMod};

use crate::check_support::read_text;

const TEST_DIRECTORIES: [&str; 3] = ["tests", "examples", "benches"];
const TEST_FILE: &str = "tests.rs";
const TEST_SEPARATORS: [char; 2] = ['_', '-'];
const MODULE_FILE: &str = "mod.rs";
const MANIFEST_FILE: &str = "Cargo.toml";
const SOURCE_DIRECTORY: &str = "src";
const DEFAULT_LIBRARY: &str = "src/lib.rs";
const DEFAULT_BINARY: &str = "src/main.rs";
const BINARY_DIRECTORY: &str = "src/bin";
const BINARY_MAIN: &str = "main.rs";
const RUST_EXTENSION: &str = "rs";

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
        .strip_suffix(TEST_FILE)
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

fn path_override(attribute: &Attribute) -> Option<()> {
    attribute.path().is_ident("path").then_some(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Declaration {
    Absent,
    Plain,
    TestOnly,
}

fn module_declaration(module: &ItemMod) -> Declaration {
    let test_only = module.attrs.iter().find_map(cfg_test).is_some()
        && module.attrs.iter().find_map(path_override).is_none();
    if test_only {
        Declaration::TestOnly
    } else {
        Declaration::Plain
    }
}

fn declaration(parent: &Path, name: &str) -> Result<Declaration, String> {
    let Ok(file) = syn::parse_file(&read_text(parent)?) else {
        return Ok(Declaration::Absent);
    };
    let declarations: Vec<Declaration> = file
        .items
        .iter()
        .filter_map(|item| {
            if let Item::Mod(module) = item
                && module.content.is_none()
                && module.ident == name
            {
                Some(module_declaration(module))
            } else {
                None
            }
        })
        .collect();
    Ok(if declarations.is_empty() {
        Declaration::Absent
    } else if declarations.contains(&Declaration::Plain) {
        Declaration::Plain
    } else {
        Declaration::TestOnly
    })
}

fn binary_roots(package: &Path) -> Vec<PathBuf> {
    let mut roots = vec![package.join(DEFAULT_BINARY)];
    if let Ok(listing) = fs::read_dir(package.join(BINARY_DIRECTORY)) {
        for entry in listing.flatten() {
            let path = entry.path();
            if path.is_dir() {
                roots.push(path.join(BINARY_MAIN));
            } else if path
                .extension()
                .is_some_and(|extension| extension == RUST_EXTENSION)
            {
                roots.push(path);
            }
        }
    }
    roots
}

fn declared_roots(package: &Path, manifest: &toml::Table) -> Vec<PathBuf> {
    let library = manifest
        .get("lib")
        .and_then(|library| library.get("path"))
        .and_then(toml::Value::as_str)
        .unwrap_or(DEFAULT_LIBRARY);
    let mut roots = vec![package.join(library)];
    roots.extend(
        manifest
            .get("bin")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|binary| binary.get("path").and_then(toml::Value::as_str))
            .map(|path| package.join(path)),
    );
    roots.extend(binary_roots(package));
    roots
}

fn manifest_roots(directory: &Path) -> Option<Vec<PathBuf>> {
    let manifest = directory.join(MANIFEST_FILE);
    if !manifest.is_file() {
        return None;
    }
    let parsed = read_text(&manifest)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok());
    match parsed {
        Some(table) if table.contains_key("package") => Some(declared_roots(directory, &table)),
        Some(_) => None,
        None => Some(Vec::new()),
    }
}

fn default_roots(ancestors: &[&Path]) -> Vec<PathBuf> {
    ancestors
        .iter()
        .find(|directory| {
            directory
                .file_name()
                .is_some_and(|name| name == SOURCE_DIRECTORY)
        })
        .and_then(|source| source.parent())
        .map_or_else(Vec::new, |package| {
            declared_roots(package, &toml::Table::new())
        })
}

fn crate_roots(workspace: &Path, file: &Path) -> Vec<PathBuf> {
    let ancestors: Vec<&Path> = file
        .ancestors()
        .skip(1)
        .take_while(|directory| directory.starts_with(workspace))
        .collect();
    let mut roots = ancestors
        .iter()
        .copied()
        .find_map(manifest_roots)
        .unwrap_or_else(|| default_roots(&ancestors));
    roots.retain(|root| root.is_file());
    roots
}

fn module_owner(file: &Path) -> Option<(String, PathBuf)> {
    let name = file.file_name()?.to_str()?;
    let directory = file.parent()?;
    if name == MODULE_FILE {
        let module = directory.file_name()?.to_str()?;
        Some((String::from(module), directory.parent()?.to_path_buf()))
    } else {
        let module = name.strip_suffix(".rs")?;
        Some((String::from(module), directory.to_path_buf()))
    }
}

fn parent_files(roots: &[PathBuf], directory: &Path) -> Vec<PathBuf> {
    let root_parents: Vec<PathBuf> = roots
        .iter()
        .filter(|root| root.parent() == Some(directory))
        .cloned()
        .collect();
    if !root_parents.is_empty() {
        return root_parents;
    }
    let mut owners = vec![directory.join(MODULE_FILE)];
    if let (Some(above), Some(name)) = (directory.parent(), directory.file_name()) {
        let mut sibling = name.to_os_string();
        sibling.push(".rs");
        owners.push(above.join(sibling));
    }
    owners.retain(|owner| owner.is_file() && !roots.contains(owner));
    if owners.len() == 1 {
        owners
    } else {
        Vec::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    Unreached,
    Compiled,
    TestOnly,
}

fn reach(roots: &[PathBuf], file: &Path) -> Result<Reach, String> {
    if roots.iter().any(|root| root == file) {
        return Ok(Reach::Compiled);
    }
    let Some((module, directory)) = module_owner(file) else {
        return Ok(Reach::Unreached);
    };
    let mut paths = Vec::new();
    for parent in parent_files(roots, &directory) {
        let through = match declaration(&parent, &module)? {
            Declaration::Absent => continue,
            Declaration::Plain => reach(roots, &parent)?,
            Declaration::TestOnly => match reach(roots, &parent)? {
                Reach::Unreached => Reach::Unreached,
                Reach::Compiled | Reach::TestOnly => Reach::TestOnly,
            },
        };
        paths.push(through);
    }
    Ok(if paths.contains(&Reach::Compiled) {
        Reach::Compiled
    } else if paths.is_empty() || paths.contains(&Reach::Unreached) {
        Reach::Unreached
    } else {
        Reach::TestOnly
    })
}

pub(crate) fn source_role(workspace: &Path, file: &Path) -> Result<SourceRole, String> {
    match file.strip_prefix(workspace).map(llvm_cov_scope) {
        Ok(ReportScope::DroppedAsTest) => Ok(match reach(&crate_roots(workspace, file), file)? {
            Reach::TestOnly => SourceRole::Test,
            Reach::Compiled | Reach::Unreached => SourceRole::Product,
        }),
        Ok(ReportScope::Reported) | Err(_) => Ok(SourceRole::Product),
    }
}
