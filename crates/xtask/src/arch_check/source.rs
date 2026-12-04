use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

mod ast;
mod cache;
mod composition;
mod endpoint;
pub(super) mod identity_confirmation;
mod order_collector;
mod schema_surface;

use proc_macro2::TokenTree;
use syn::visit::Visit;

use super::metadata::{MemberPackage, Workspace};
use super::rules::SourceRules;
use super::tokens::{ConstMarkers, Markers, Words, collect_consts};
use super::{CheckFailure, CrateName, Finding, Rule};
use ast::{AstRules, Hits};
use cache::{Parsed, ParsedCache, Scan, ScanKey, SourceCache, SurfaceKey};

#[derive(Debug, Clone)]
struct SourceFile {
    relative: String,
    markers: Markers,
    consts: Vec<ConstMarkers>,
    hits: Hits,
}

fn io_failure(path: &Path, error: std::io::Error) -> CheckFailure {
    CheckFailure::Io {
        path: path.to_path_buf(),
        error,
    }
}

fn package_files(
    directory: &Path,
    skipped: &BTreeSet<PathBuf>,
) -> Result<Vec<PathBuf>, CheckFailure> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        for listed in fs::read_dir(&current).map_err(|error| io_failure(&current, error))? {
            let entry = listed.map_err(|error| io_failure(&current, error))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|error| io_failure(&path, error))?;
            if !kind.is_dir() {
                files.push(path);
            } else if !skipped.contains(&path) {
                pending.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn relative_text(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .ok()
        .unwrap_or(path)
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn host_allowed(rules: &SourceRules, crate_name: &CrateName, relative: &str) -> Option<()> {
    (rules.host_crates.contains(crate_name) || rules.host_files.contains(relative)).then_some(())
}

fn scan_rust(
    rules: &SourceRules,
    package: &MemberPackage,
    relative: &str,
    (text, parsed): (&str, &Parsed),
    findings: &mut BTreeSet<Finding>,
) -> Option<SourceFile> {
    let crate_name = &package.name;
    let (Some(file), Some(stream)) = (&parsed.file, &parsed.stream) else {
        findings.insert(Finding::new(Rule::SourceParse, String::from(relative)));
        return None;
    };
    findings.extend(
        endpoint::check(relative, file, stream, &rules.host_needle)
            .into_iter()
            .map(|rule| Finding::new(rule, String::from(relative))),
    );
    findings.extend(
        identity_confirmation::check(
            &rules.identity_confirmation,
            &identity_confirmation::CheckContext {
                crate_name,
                source_aliases: &package.source_aliases,
                relative,
                text,
                file,
                tokens: stream,
            },
        )
        .into_iter()
        .map(|rule| Finding::new(rule, String::from(relative))),
    );
    if order_collector::mentions_collector(&rules.order_collector, crate_name, relative, stream) {
        findings.insert(Finding::new(
            Rule::OrderCollectorStart,
            String::from(relative),
        ));
    }
    let mut ast = AstRules::new(rules, crate_name, relative, file);
    ast.visit_file(file);
    findings.extend(
        ast.found
            .iter()
            .map(|rule| Finding::new(*rule, String::from(relative))),
    );
    let words = Words {
        write_means: &rules.write_means,
        order_words: &rules.order_words,
    };
    let trees: Vec<TokenTree> = stream.clone().into_iter().collect();
    let mut markers = Markers::default();
    markers.absorb(words, &trees);
    let mut consts = Vec::new();
    collect_consts(words, &trees, &mut consts);
    Some(SourceFile {
        relative: String::from(relative),
        markers,
        consts,
        hits: ast.hits,
    })
}

fn scan_bytes(
    (rules, cache): (&SourceRules, &mut ParsedCache),
    root: &Path,
    package: &MemberPackage,
    path: &Path,
    bytes: Vec<u8>,
) -> Scan {
    let mut findings = BTreeSet::new();
    let relative = relative_text(root, path);
    let lowered = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
    if lowered.contains(&rules.host_needle.to_ascii_lowercase())
        && host_allowed(rules, &package.name, &relative).is_none()
    {
        findings.insert(Finding::new(Rule::TossHost, relative.clone()));
    }
    if path.extension().is_none_or(|extension| extension != "rs") {
        return Scan {
            findings,
            file: None,
        };
    }
    if let Ok(text) = String::from_utf8(bytes) {
        let uncached;
        let parsed = if let Some(parsed) = cache.remember(path, &text) {
            parsed
        } else {
            uncached = Parsed::new(&text);
            &uncached
        };
        let file = scan_rust(rules, package, &relative, (&text, parsed), &mut findings);
        return Scan { findings, file };
    }
    findings.insert(Finding::new(Rule::SourceParse, relative));
    Scan {
        findings,
        file: None,
    }
}

fn scan_file(
    (rules, cache): (&SourceRules, &mut SourceCache),
    root: &Path,
    package: &MemberPackage,
    path: &Path,
    findings: &mut BTreeSet<Finding>,
) -> Result<Option<SourceFile>, CheckFailure> {
    let bytes = fs::read(path).map_err(|error| io_failure(path, error))?;
    let key = ScanKey {
        root: root.to_path_buf(),
        crate_name: package.name.clone(),
        source_aliases: package.source_aliases.clone(),
        bytes,
    };
    let scan = if let Some(scan) = cache.scans.lookup(path, &key) {
        scan
    } else {
        let scan = scan_bytes(
            (rules, &mut cache.parsed),
            root,
            package,
            path,
            key.bytes.clone(),
        );
        cache.scans.store(path, key, scan.clone());
        scan
    };
    findings.extend(scan.findings);
    Ok(scan.file)
}

fn marked_consts(files: &[SourceFile], pick: fn(&Markers) -> &Vec<String>) -> BTreeSet<String> {
    let consts: Vec<&ConstMarkers> = files.iter().flat_map(|file| &file.consts).collect();
    let mut marked: BTreeSet<String> = consts
        .iter()
        .filter(|item| !pick(&item.markers).is_empty())
        .map(|item| item.name.clone())
        .collect();
    loop {
        let grown: BTreeSet<String> = consts
            .iter()
            .filter(|item| !item.markers.idents.is_disjoint(&marked))
            .map(|item| item.name.clone())
            .filter(|name| !marked.contains(name))
            .collect();
        if grown.is_empty() {
            return marked;
        }
        marked.extend(grown);
    }
}

fn order_paths(markers: &Markers) -> &Vec<String> {
    &markers.order_paths
}

fn write_means(markers: &Markers) -> &Vec<String> {
    &markers.write_means
}

fn order_writes(files: &[SourceFile], findings: &mut BTreeSet<Finding>) {
    let order_consts = marked_consts(files, order_paths);
    let write_consts = marked_consts(files, write_means);
    for file in files {
        let has_order =
            !file.markers.order_paths.is_empty() || !file.markers.idents.is_disjoint(&order_consts);
        let has_write =
            !file.hits.write.is_empty() || !file.markers.idents.is_disjoint(&write_consts);
        if has_order && has_write {
            findings.insert(Finding::new(Rule::TossOrderWrite, file.relative.clone()));
        }
    }
}

fn crate_files<'files>(
    by_crate: &'files BTreeMap<&CrateName, Vec<SourceFile>>,
    name: &CrateName,
) -> impl Iterator<Item = &'files SourceFile> {
    by_crate.get(name).into_iter().flatten()
}

fn http_write_means(
    rules: &SourceRules,
    by_crate: &BTreeMap<&CrateName, Vec<SourceFile>>,
    findings: &mut BTreeSet<Finding>,
) {
    for row in &rules.http_writes {
        for file in crate_files(by_crate, &row.dependent) {
            if !row.allowed_files.contains(&file.relative) && !file.hits.write.is_empty() {
                findings.insert(Finding::new(Rule::HttpWriteMeans, file.relative.clone()));
            }
            if !file.hits.export.is_empty() {
                findings.insert(Finding::new(Rule::HttpWriteExport, file.relative.clone()));
            }
        }
    }
    for name in &rules.socket_crates {
        findings.extend(
            crate_files(by_crate, name)
                .filter(|file| !file.hits.socket.is_empty())
                .map(|file| Finding::new(Rule::HttpSocketMeans, file.relative.clone())),
        );
    }
}

fn surface_findings(
    root: &Path,
    package: &MemberPackage,
    texts: &[(PathBuf, String)],
    cache: &mut ParsedCache,
) -> BTreeSet<Finding> {
    let uncached: Vec<Option<Parsed>> = texts
        .iter()
        .map(|(path, text)| {
            cache
                .remember(path, text)
                .is_none()
                .then(|| Parsed::new(text))
        })
        .collect();
    let parsed: Vec<(String, &syn::File)> = texts
        .iter()
        .zip(&uncached)
        .filter_map(|((path, text), owned)| {
            owned
                .as_ref()
                .or_else(|| cache.cached(path, text))
                .and_then(|source| source.file.as_ref())
                .map(|file| (relative_text(root, path), file))
        })
        .collect();
    schema_surface::check(&parsed, &package.schema_names)
        .into_iter()
        .map(|path| Finding::new(Rule::SchemaSurface, path))
        .chain(
            composition::check(&parsed, &package.source_aliases)
                .into_iter()
                .map(|path| Finding::new(Rule::AdapterConstruction, path)),
        )
        .collect()
}

fn package_surface(
    workspace: &Workspace,
    package: &MemberPackage,
    (skipped, cache): (&BTreeSet<PathBuf>, &mut SourceCache),
    findings: &mut BTreeSet<Finding>,
) -> Result<(), CheckFailure> {
    let mut texts = Vec::new();
    for path in package_files(&package.directory, skipped)?
        .into_iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
    {
        let text = fs::read_to_string(&path).map_err(|error| io_failure(&path, error))?;
        texts.push((path, text));
    }
    let key = SurfaceKey {
        root: workspace.root.clone(),
        schema_names: package.schema_names.clone(),
        source_aliases: package.source_aliases.clone(),
        texts,
    };
    let surface = if let Some(surface) = cache::surface_lookup(&package.directory, &key) {
        surface
    } else {
        let surface = surface_findings(&workspace.root, package, &key.texts, &mut cache.parsed);
        cache::surface_store(&package.directory, key, surface.clone());
        surface
    };
    findings.extend(surface);
    Ok(())
}

pub(crate) fn check_sources(
    rules: &SourceRules,
    workspace: &Workspace,
) -> Result<BTreeSet<Finding>, CheckFailure> {
    cache::with_cache(|cache| check_sources_cached(rules, workspace, cache))
}

fn check_sources_cached(
    rules: &SourceRules,
    workspace: &Workspace,
    cache: &mut SourceCache,
) -> Result<BTreeSet<Finding>, CheckFailure> {
    cache.scans.select(rules);
    let mut findings = BTreeSet::new();
    let mut by_crate: BTreeMap<&CrateName, Vec<SourceFile>> = BTreeMap::new();
    let mut skipped: BTreeSet<PathBuf> = workspace
        .packages
        .iter()
        .map(|package| package.directory.clone())
        .collect();
    skipped.insert(workspace.target_directory.clone());
    for package in &workspace.packages {
        for path in package_files(&package.directory, &skipped)? {
            if let Some(file) = scan_file(
                (rules, &mut *cache),
                &workspace.root,
                package,
                &path,
                &mut findings,
            )? {
                by_crate.entry(&package.name).or_default().push(file);
            }
        }
    }
    for (crate_name, files) in &by_crate {
        if !rules.order_write_crates.contains(crate_name) {
            order_writes(files, &mut findings);
        }
    }
    for package in workspace.packages.iter().filter(|package| {
        rules.schema_surface_crates.contains(&package.name)
            || package.name == CrateName::new("src-tauri")
    }) {
        package_surface(workspace, package, (&skipped, &mut *cache), &mut findings)?;
    }
    http_write_means(rules, &by_crate, &mut findings);
    Ok(findings)
}
