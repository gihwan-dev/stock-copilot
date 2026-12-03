use std::fs;
use std::path::{Component, Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::Visit;
use syn::{Attribute, Expr, File, Item, ItemMod, Lit, Meta};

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
const BUILD_SCRIPT: &str = "build.rs";
const OTHER_TARGETS: [&str; 3] = ["example", "test", "bench"];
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
    attribute
        .parse_args::<syn::Ident>()
        .is_ok_and(|predicate| predicate == "test")
        .then_some(())
}

fn names_path(tokens: TokenStream) -> Option<()> {
    tokens.into_iter().find_map(|tree| match tree {
        TokenTree::Ident(ident) => (ident == "path").then_some(()),
        TokenTree::Group(group) => names_path(group.stream()),
        TokenTree::Punct(_) | TokenTree::Literal(_) => None,
    })
}

fn path_attribute(attribute: &Attribute) -> Option<()> {
    if attribute.path().is_ident("path") {
        return Some(());
    }
    match &attribute.meta {
        Meta::List(list) if attribute.path().is_ident("cfg_attr") => {
            names_path(list.tokens.clone())
        }
        Meta::List(_) | Meta::Path(_) | Meta::NameValue(_) => None,
    }
}

struct PathAttributes(Vec<()>);

impl<'ast> Visit<'ast> for PathAttributes {
    fn visit_attribute(&mut self, i: &'ast Attribute) {
        self.0.extend(path_attribute(i));
    }
}

fn literal_path(attribute: &Attribute) -> Option<String> {
    if attribute.path().is_ident("path")
        && let Meta::NameValue(pair) = &attribute.meta
        && let Expr::Lit(literal) = &pair.value
        && let Lit::Str(text) = &literal.lit
    {
        Some(text.value())
    } else {
        None
    }
}

fn path_targets(file: &File, directory: &Path) -> Option<Vec<PathBuf>> {
    let mut attributes = PathAttributes(Vec::new());
    attributes.visit_file(file);
    let mut targets = Vec::new();
    for item in &file.items {
        if let Item::Mod(module) = item
            && module.content.is_none()
        {
            targets.extend(
                module
                    .attrs
                    .iter()
                    .filter_map(literal_path)
                    .map(|path| directory.join(path)),
            );
        }
    }
    (targets.len() == attributes.0.len()).then_some(targets)
}

fn same_file(left: &Path, right: &Path) -> Option<()> {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(first), Ok(second)) => (first == second).then_some(()),
        (Ok(_) | Err(_), Ok(_) | Err(_)) => None,
    }
}

fn rewires_modules(file: &File, parent: &Path, target: &Path) -> Option<()> {
    let expanded = file.items.iter().find_map(|item| {
        if let Item::Macro(_) = item {
            Some(())
        } else {
            None
        }
    });
    if expanded.is_some() {
        return expanded;
    }
    let directory = parent.parent()?;
    let Some(targets) = path_targets(file, directory) else {
        return Some(());
    };
    targets
        .iter()
        .find_map(|redirected| same_file(redirected, target))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Declaration {
    Absent,
    Plain,
    TestOnly,
}

fn module_declaration(module: &ItemMod) -> Declaration {
    let conditions: Vec<&Attribute> = module
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("cfg"))
        .collect();
    let redirected = module.attrs.iter().find_map(path_attribute);
    match conditions.as_slice() {
        [only] if cfg_test(only).is_some() && redirected.is_none() => Declaration::TestOnly,
        _ => Declaration::Plain,
    }
}

fn declaration(parent: &Path, name: &str, target: &Path) -> Result<Declaration, String> {
    let Ok(file) = syn::parse_file(&read_text(parent)?) else {
        return Ok(Declaration::Absent);
    };
    if rewires_modules(&file, parent, target).is_some() {
        return Ok(Declaration::Plain);
    }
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CrateRoots {
    pub(crate) product: Vec<PathBuf>,
    pub(crate) other: Vec<PathBuf>,
}

impl CrateRoots {
    fn contains(&self, file: &Path) -> Option<()> {
        self.product
            .iter()
            .chain(&self.other)
            .any(|root| root == file)
            .then_some(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Discovery {
    Enabled,
    Disabled,
}

fn discovery(section: &toml::Table, key: &str) -> Option<Discovery> {
    match section.get(key) {
        None | Some(toml::Value::Boolean(true)) => Some(Discovery::Enabled),
        Some(toml::Value::Boolean(false)) => Some(Discovery::Disabled),
        Some(_) => None,
    }
}

fn discovered(directory: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    if let Ok(listing) = fs::read_dir(directory) {
        for entry in listing.flatten() {
            let path = entry.path();
            let label = if path.is_dir() {
                path.file_name()
            } else {
                path.file_stem()
            };
            let Some(name) = label.and_then(|text| text.to_str()).map(String::from) else {
                continue;
            };
            if path.is_dir() {
                found.push((name, path.join(BINARY_MAIN)));
            } else if path
                .extension()
                .is_some_and(|extension| extension == RUST_EXTENSION)
            {
                found.push((name, path));
            }
        }
    }
    found.retain(|(_, path)| path.is_file());
    found
}

fn explicit_binary(
    package: &Path,
    entry: &toml::Value,
    inferred: &[(String, PathBuf)],
) -> Option<(String, PathBuf)> {
    let table = entry.as_table()?;
    let name = String::from(table.get("name")?.as_str()?);
    if let Some(path) = table.get("path") {
        return Some((name, package.join(path.as_str()?)));
    }
    let matching: Vec<&PathBuf> = inferred
        .iter()
        .filter(|(inferred_name, _)| *inferred_name == name)
        .map(|(_, path)| path)
        .collect();
    match matching.as_slice() {
        [] => {
            let fallback = package.join(BINARY_DIRECTORY).join(format!("{name}.rs"));
            Some((name, fallback))
        }
        [only] => Some((name, (*only).clone())),
        _ => None,
    }
}

fn product_roots(
    package: &Path,
    manifest: &toml::Table,
    section: &toml::Table,
) -> Option<Vec<PathBuf>> {
    let mut roots = Vec::new();
    match manifest.get("lib") {
        Some(library) => roots.push(
            package.join(
                library
                    .as_table()?
                    .get("path")
                    .map_or(Some(DEFAULT_LIBRARY), toml::Value::as_str)?,
            ),
        ),
        None => {
            if discovery(section, "autolib")? == Discovery::Enabled {
                roots.push(package.join(DEFAULT_LIBRARY));
            }
        }
    }
    let mut inferred = discovered(&package.join(BINARY_DIRECTORY));
    let main = package.join(DEFAULT_BINARY);
    if main.is_file() {
        let name = section
            .get("name")
            .and_then(toml::Value::as_str)
            .map_or_else(String::new, String::from);
        inferred.push((name, main));
    }
    let explicit = match manifest.get("bin") {
        None => Vec::new(),
        Some(binaries) => binaries
            .as_array()?
            .iter()
            .map(|entry| explicit_binary(package, entry, &inferred))
            .collect::<Option<Vec<_>>>()?,
    };
    if discovery(section, "autobins")? == Discovery::Enabled {
        roots.extend(
            inferred
                .iter()
                .filter(|(name, path)| {
                    !explicit
                        .iter()
                        .any(|(declared, target)| declared == name || target == path)
                })
                .map(|(_, path)| path.clone()),
        );
    }
    roots.extend(explicit.into_iter().map(|(_, path)| path));
    Some(roots)
}

fn other_roots(package: &Path, manifest: &toml::Table, section: &toml::Table) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    match section.get("build") {
        Some(toml::Value::Boolean(false)) => {}
        Some(toml::Value::String(path)) => roots.push(package.join(path)),
        Some(toml::Value::Array(paths)) => roots.extend(
            paths
                .iter()
                .filter_map(toml::Value::as_str)
                .map(|path| package.join(path)),
        ),
        Some(_) | None => roots.push(package.join(BUILD_SCRIPT)),
    }
    for kind in OTHER_TARGETS {
        roots.extend(
            manifest
                .get(kind)
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|target| target.get("path").and_then(toml::Value::as_str))
                .map(|path| package.join(path)),
        );
    }
    for directory in TEST_DIRECTORIES {
        roots.extend(
            discovered(&package.join(directory))
                .into_iter()
                .map(|(_, path)| path),
        );
    }
    roots
}

fn declared_roots(package: &Path, manifest: &toml::Table) -> CrateRoots {
    let empty = toml::Table::new();
    let found = match manifest.get("package") {
        None => Some(&empty),
        Some(section) => section.as_table(),
    };
    let Some(section) = found else {
        return CrateRoots::default();
    };
    let Some(mut product) = product_roots(package, manifest, section) else {
        return CrateRoots::default();
    };
    let mut other = other_roots(package, manifest, section);
    product.retain(|root| root.is_file());
    other.retain(|root| root.is_file());
    CrateRoots { product, other }
}

pub(crate) fn manifest_roots(directory: &Path) -> Option<CrateRoots> {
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
        None => Some(CrateRoots::default()),
    }
}

fn default_roots(ancestors: &[&Path]) -> CrateRoots {
    ancestors
        .iter()
        .find(|directory| {
            directory
                .file_name()
                .is_some_and(|name| name == SOURCE_DIRECTORY)
        })
        .and_then(|source| source.parent())
        .map_or_else(CrateRoots::default, |package| {
            declared_roots(package, &toml::Table::new())
        })
}

fn crate_roots(workspace: &Path, file: &Path) -> CrateRoots {
    let ancestors: Vec<&Path> = file
        .ancestors()
        .skip(1)
        .take_while(|directory| directory.starts_with(workspace))
        .collect();
    ancestors
        .iter()
        .copied()
        .find_map(manifest_roots)
        .unwrap_or_else(|| default_roots(&ancestors))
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

fn parent_files(roots: &CrateRoots, directory: &Path) -> Option<Vec<PathBuf>> {
    let mut parents: Vec<PathBuf> = roots
        .product
        .iter()
        .chain(&roots.other)
        .filter(|root| root.parent() == Some(directory))
        .cloned()
        .collect();
    let mut owners = vec![directory.join(MODULE_FILE)];
    if let (Some(above), Some(name)) = (directory.parent(), directory.file_name()) {
        let mut sibling = name.to_os_string();
        sibling.push(".rs");
        owners.push(above.join(sibling));
    }
    owners.retain(|owner| owner.is_file() && roots.contains(owner).is_none());
    if owners.len() > 1 {
        return None;
    }
    parents.extend(owners);
    Some(parents)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    Unreached,
    Compiled,
    TestOnly,
}

fn reach(roots: &CrateRoots, file: &Path) -> Result<Reach, String> {
    if roots.product.iter().any(|root| root == file) {
        return Ok(Reach::Compiled);
    }
    if roots.other.iter().any(|root| root == file) {
        return Ok(Reach::Unreached);
    }
    let Some((module, directory)) = module_owner(file) else {
        return Ok(Reach::Unreached);
    };
    let Some(parents) = parent_files(roots, &directory) else {
        return Ok(Reach::Unreached);
    };
    let mut paths = Vec::new();
    for parent in parents {
        let through = match declaration(&parent, &module, file)? {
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
