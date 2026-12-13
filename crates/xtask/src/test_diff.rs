mod approval;
mod bundle;
mod crates;
mod modules;

#[cfg(test)]
mod approval_tests;

#[cfg(test)]
mod bundle_perf_tests;

#[cfg(test)]
mod h56_tests;

#[cfg(test)]
mod h62_tests;

#[cfg(test)]
mod perf_equivalence_tests;

#[cfg(test)]
mod platform_split_tests;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::check_support::{Finding, read_text, report, workspace_root};
use crate::git_base::{git, output};
use crate::nextest_list::{list_tests, list_tests_excluding, list_tests_with_config};
use crates::crate_roots;
pub(crate) use modules::STANDARD_MACROS;
use modules::{ModuleRecord, Scan, Walker, has_tests};

pub(crate) const EXCLUDED_PREFIXES: [&str; 1] = ["harness/"];
const LIST_LABEL: &str = "cargo nextest list";
const SYMLINK_MODE: &str = "120000";
const SCOPE_KEYWORDS: [&str; 3] = ["self", "super", "crate"];

pub(crate) type Sources = BTreeMap<String, String>;

pub(crate) type Files = BTreeMap<String, Vec<u8>>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rule {
    Removed(String),
    Modified(String),
    NotListed(String),
    CountDecreased { base: usize, current: usize },
    Unreachable(String),
    SupportRemoved(String),
    SupportModified(String),
    Shadowing(String),
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Removed(id) => write!(f, "test-diff:removed:{id}"),
            Self::Modified(id) => write!(f, "test-diff:modified:{id}"),
            Self::NotListed(name) => write!(f, "test-diff:not-listed:{name}"),
            Self::CountDecreased { base, current } => {
                write!(f, "test-diff:count-decreased:{base}->{current}")
            }
            Self::Unreachable(path) => write!(f, "test-diff:unreachable:{path}"),
            Self::SupportRemoved(id) => write!(f, "test-diff:support-removed:{id}"),
            Self::SupportModified(id) => write!(f, "test-diff:support-modified:{id}"),
            Self::Shadowing(id) => write!(f, "test-diff:shadowing:{id}"),
        }
    }
}

pub(crate) fn in_scope(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "rs")
        && !EXCLUDED_PREFIXES
            .iter()
            .any(|prefix| path.starts_with(prefix))
}

fn is_test_diff_path(path: &str) -> bool {
    in_scope(path)
        || path == ROOT_MANIFEST
        || path.ends_with("/Cargo.toml")
        || path == "harness/test-diff/approvals.toml"
        || path.starts_with("harness/test-diff/bundles/")
}

pub(crate) fn sources(files: &Files) -> Sources {
    files
        .iter()
        .filter(|(path, _)| in_scope(path))
        .map(|(path, bytes)| (path.clone(), String::from_utf8_lossy(bytes).into_owned()))
        .collect()
}

fn merge_scan(target: &mut Scan, part: Scan) {
    for (key, value) in part.tests {
        target.tests.entry(key).or_default().push_str(&value);
    }
    for (key, values) in part.test_identifiers {
        target
            .test_identifiers
            .entry(key)
            .or_default()
            .extend(values);
    }
    for (key, values) in part.support_identifiers {
        target
            .support_identifiers
            .entry(key)
            .or_default()
            .extend(values);
    }
    for (key, values) in part.test_calls {
        target.test_calls.entry(key).or_default().extend(values);
    }
    for (key, values) in part.support_calls {
        target.support_calls.entry(key).or_default().extend(values);
    }
    for (key, locals) in part.test_locals {
        let slot = target.test_locals.entry(key).or_default();
        slot.functions.extend(locals.functions);
        slot.uses.extend(locals.uses);
    }
    for (key, locals) in part.support_locals {
        let slot = target.support_locals.entry(key).or_default();
        slot.functions.extend(locals.functions);
        slot.uses.extend(locals.uses);
    }
    for (key, sites) in part.support_sites {
        target.support_sites.entry(key).or_default().extend(sites);
    }
    for (key, file) in part.module_files {
        target.module_files.entry(key).or_insert(file);
    }
    for (key, record) in part.modules {
        let slot = target.modules.entry(key).or_default();
        slot.testing = slot.testing || record.testing;
        slot.identifiers.extend(record.identifiers);
        for (support_key, fingerprint) in record.support {
            slot.support
                .entry(support_key)
                .or_default()
                .push_str(&fingerprint);
        }
    }
    target.reached.extend(part.reached);
}

fn walk_single_root(texts: &Sources, root: &crates::Root) -> Scan {
    let mut part = Scan::default();
    Walker {
        sources: texts,
        binary: root.binary.clone(),
        scan: &mut part,
    }
    .walk_root(&root.file);
    part
}

fn walk_worker_queue<F>(
    roots: &[crates::Root],
    next_index: &AtomicUsize,
    walk: &F,
) -> Vec<(usize, Scan)>
where
    F: Fn(&crates::Root) -> Scan + Sync,
{
    let mut local = Vec::new();
    loop {
        let index = next_index.fetch_add(1, Ordering::Relaxed);
        let Some(root) = roots.get(index) else {
            break;
        };
        local.push((index, walk(root)));
    }
    local
}

fn join_walk_handles(
    handles: Vec<thread::ScopedJoinHandle<'_, Vec<(usize, Scan)>>>,
) -> Result<BTreeMap<usize, Scan>, String> {
    let mut collected = BTreeMap::new();
    let mut worker_error: Option<String> = None;
    for handle in handles {
        match handle.join() {
            Ok(parts) => collected.extend(parts),
            Err(_) => {
                if worker_error.is_none() {
                    worker_error =
                        Some(String::from("test-diff 병렬 스캔 스레드가 비정상 종료했다"));
                }
            }
        }
    }
    match worker_error {
        Some(error) => Err(error),
        None => Ok(collected),
    }
}

fn parallel_walk_roots_with<F>(roots: &[crates::Root], walk: F) -> Result<Vec<Scan>, String>
where
    F: Fn(&crates::Root) -> Scan + Sync,
{
    if roots.len() <= 1 {
        return Ok(roots.iter().map(&walk).collect());
    }
    let workers = thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(roots.len());
    if workers <= 1 {
        return Ok(roots.iter().map(&walk).collect());
    }
    let next_index = AtomicUsize::new(0);
    let ordered = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| scope.spawn(|| walk_worker_queue(roots, &next_index, &walk)))
            .collect();
        join_walk_handles(handles)
    })?;
    if ordered.len() != roots.len() {
        return Err(format!(
            "test-diff 병렬 스캔 결과가 누락됐다: 기대 {}개, 실제 {}개",
            roots.len(),
            ordered.len()
        ));
    }
    Ok(ordered.into_values().collect())
}

fn parallel_walk_roots(texts: &Sources, roots: &[crates::Root]) -> Result<Vec<Scan>, String> {
    parallel_walk_roots_with(roots, |root| walk_single_root(texts, root))
}

fn serial_scan_files(files: &Files) -> Scan {
    let texts = sources(files);
    let mut combined = Scan::default();
    for root in crate_roots(files) {
        Walker {
            sources: &texts,
            binary: root.binary,
            scan: &mut combined,
        }
        .walk_root(&root.file);
    }
    combined
}

fn root_directory_prefix(file: &str) -> Option<String> {
    file.rsplit_once('/')
        .map(|(directory, _)| format!("{directory}/"))
}

pub(crate) fn try_scan(files: &Files) -> Result<Scan, String> {
    let texts = sources(files);
    let roots = crate_roots(files);
    let mut combined = Scan::default();
    for part in parallel_walk_roots(&texts, &roots)? {
        merge_scan(&mut combined, part);
    }
    Ok(combined)
}

pub(crate) fn scan(files: &Files) -> Scan {
    match try_scan(files) {
        Ok(combined) => combined,
        Err(_) => serial_scan_files(files),
    }
}

fn unreachable_findings_from_texts(texts: &Sources, scan: &Scan) -> BTreeSet<Finding<Rule>> {
    texts
        .iter()
        .filter(|(path, source)| !scan.reached.contains(*path) && has_tests(source))
        .map(|(path, _)| Finding::whole_file(path, Rule::Unreachable(path.clone())))
        .collect()
}

fn use_leaves(tree: &str) -> Vec<String> {
    let mut leaves = Vec::new();
    let mut prefix: Vec<String> = Vec::new();
    let mut current = String::new();
    for next in tree.chars() {
        match next {
            '{' => {
                prefix.push(current.trim().trim_end_matches("::").trim().to_owned());
                current.clear();
            }
            ',' | '}' => {
                let leaf = current.trim().to_owned();
                if !leaf.is_empty() {
                    let parent = prefix.last().map_or_else(String::new, Clone::clone);
                    leaves.push((parent, leaf));
                }
                current.clear();
                if next == '}' {
                    prefix.pop();
                }
            }
            _ => current.push(next),
        }
    }
    let rest = current.trim().to_owned();
    if !rest.is_empty() {
        leaves.push((String::new(), rest));
    }
    leaves
        .into_iter()
        .filter_map(|(parent, leaf)| {
            let words: Vec<&str> = leaf
                .split(|next: char| !(next.is_alphanumeric() || next == '_'))
                .filter(|word| !word.is_empty())
                .collect();
            match words.as_slice() {
                [.., "as", alias] => Some(String::from(*alias)),
                [.., "self"] | [] => parent
                    .rsplit(|next: char| !(next.is_alphanumeric() || next == '_'))
                    .find(|word| !word.is_empty())
                    .map(String::from),
                [.., last] => Some(String::from(*last)),
            }
        })
        .filter(|name| !SCOPE_KEYWORDS.contains(&name.as_str()))
        .collect()
}

fn introduced_names(kind: &str, name: &str) -> Vec<String> {
    match kind {
        "use" => use_leaves(name),
        "impl" => Vec::new(),
        _ => vec![crate::rust_names::normalize(name)],
    }
}

fn shadows(kind: &str, name: &str, base: &ModuleRecord) -> bool {
    match kind {
        "use" if name.contains('*') => true,
        "macro_rules" if STANDARD_MACROS.contains(&crate::rust_names::normalize(name).as_str()) => {
            true
        }
        _ => introduced_names(kind, name).iter().any(|introduced| {
            !introduced.is_ascii()
                || base
                    .identifiers
                    .contains(&crate::rust_names::normalize(introduced))
        }),
    }
}

fn support_findings(base: &Scan, current: &Scan) -> BTreeSet<Finding<Rule>> {
    let empty = ModuleRecord::default();
    let mut findings = BTreeSet::new();
    for (module, before) in base.modules.iter().filter(|(_, record)| record.testing) {
        let after = current.modules.get(module).unwrap_or(&empty);
        for ((kind, name), fingerprint) in &before.support {
            let id = format!("{module}::{kind} {name}");
            match after.support.get(&(kind.clone(), name.clone())) {
                None => {
                    findings.insert(Finding::whole_file(module, Rule::SupportRemoved(id)));
                }
                Some(now) if now != fingerprint => {
                    findings.insert(Finding::whole_file(module, Rule::SupportModified(id)));
                }
                Some(_) => {}
            }
        }
        for (kind, name) in after.support.keys() {
            let key = (kind.clone(), name.clone());
            if !before.support.contains_key(&key) && shadows(kind, name, before) {
                findings.insert(Finding::whole_file(
                    module,
                    Rule::Shadowing(format!("{module}::{kind} {name}")),
                ));
            }
        }
    }
    findings
}

pub(crate) struct RootScans {
    roots: Vec<(crates::Root, Scan)>,
    base_texts: Sources,
    base_unreached_tests: BTreeSet<String>,
    base_scan: Scan,
}

type RootWalkKey = (usize, Vec<(String, Option<String>)>);

pub(crate) type RootWalkCache = BTreeMap<RootWalkKey, Scan>;

fn walk_roots_or_serial(texts: &Sources, roots: &[crates::Root]) -> Vec<Scan> {
    if let Ok(parts) = parallel_walk_roots(texts, roots) {
        parts
    } else {
        roots
            .iter()
            .map(|root| walk_single_root(texts, root))
            .collect()
    }
}

fn path_belongs_to_root(path: &str, root: &crates::Root, base_part: &Scan) -> bool {
    if path == root.file || base_part.reached.contains(path) {
        return true;
    }
    match root_directory_prefix(&root.file) {
        Some(dir_prefix) => path.starts_with(&dir_prefix),
        None => !path.contains('/'),
    }
}

fn root_walk_key(
    index: usize,
    root: &crates::Root,
    base_part: &Scan,
    substituted: &Files,
    deleted: &BTreeSet<String>,
) -> RootWalkKey {
    let mut entries: Vec<(String, Option<String>)> = substituted
        .iter()
        .filter(|(path, _)| path_belongs_to_root(path, root, base_part))
        .map(|(path, bytes)| (path.clone(), Some(approval::digest(bytes))))
        .chain(
            deleted
                .iter()
                .filter(|path| path_belongs_to_root(path, root, base_part))
                .map(|path| (path.clone(), None)),
        )
        .collect();
    entries.sort();
    entries.dedup();
    (index, entries)
}

fn overlay_texts(
    base_texts: &Sources,
    substituted: &Files,
    deleted: &BTreeSet<String>,
) -> (Sources, Vec<String>) {
    let mut texts = base_texts.clone();
    let mut added = Vec::new();
    for (path, bytes) in substituted {
        if !in_scope(path) {
            continue;
        }
        if !base_texts.contains_key(path) {
            added.push(path.clone());
        }
        texts.insert(path.clone(), String::from_utf8_lossy(bytes).into_owned());
    }
    for path in deleted {
        texts.remove(path);
    }
    (texts, added)
}

fn extend_scan(target: &mut Scan, part: &Scan) {
    target.tests.extend(
        part.tests
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    target.support_identifiers.extend(
        part.support_identifiers
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    target.test_identifiers.extend(
        part.test_identifiers
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    target.modules.extend(
        part.modules
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    target.reached.extend(part.reached.iter().cloned());
}

fn compare_scans(
    before: &Scan,
    now: &Scan,
    unreachable: BTreeSet<Finding<Rule>>,
) -> BTreeSet<Finding<Rule>> {
    let mut findings: BTreeSet<Finding<Rule>> = before
        .tests
        .iter()
        .filter_map(|(id, fingerprint)| match now.tests.get(id) {
            None => Some(Finding::whole_file(id, Rule::Removed(id.clone()))),
            Some(current_fingerprint) if current_fingerprint != fingerprint => {
                Some(Finding::whole_file(id, Rule::Modified(id.clone())))
            }
            Some(_) => None,
        })
        .collect();
    findings.extend(unreachable);
    findings.extend(support_findings(before, now));
    findings
}

impl RootScans {
    pub(crate) fn from_parts(
        base_texts: Sources,
        base_roots: Vec<crates::Root>,
        base_parts: Vec<Scan>,
        base_scan: Scan,
    ) -> Self {
        let base_unreached_tests = base_texts
            .iter()
            .filter(|(path, source)| !base_scan.reached.contains(*path) && has_tests(source))
            .map(|(path, _)| path.clone())
            .collect();
        let roots = base_roots.into_iter().zip(base_parts).collect();
        Self {
            roots,
            base_texts,
            base_unreached_tests,
            base_scan,
        }
    }

    pub(crate) fn new(before: &Files) -> Self {
        let base_texts = sources(before);
        let base_roots = crate_roots(before);
        let base_parts = walk_roots_or_serial(&base_texts, &base_roots);
        let mut base_scan = Scan::default();
        for part in &base_parts {
            extend_scan(&mut base_scan, part);
        }
        Self::from_parts(base_texts, base_roots, base_parts, base_scan)
    }

    pub(crate) fn base_scan(&self) -> &Scan {
        &self.base_scan
    }

    pub(crate) fn compare_changes_cached(
        &self,
        substituted: &Files,
        deleted: &BTreeSet<String>,
        cache: &mut RootWalkCache,
    ) -> BTreeSet<Finding<Rule>> {
        if substituted.is_empty() && deleted.is_empty() {
            return BTreeSet::new();
        }
        let (texts, added) = overlay_texts(&self.base_texts, substituted, deleted);
        let added_refs: Vec<&str> = added.iter().map(String::as_str).collect();
        let changed = |path: &String| substituted.contains_key(path) || deleted.contains(path);
        let mut missing_keys: Vec<RootWalkKey> = Vec::new();
        let mut missing_roots: Vec<crates::Root> = Vec::new();
        let mut plan: Vec<Option<RootWalkKey>> = Vec::with_capacity(self.roots.len());
        for (index, (root, base_part)) in self.roots.iter().enumerate() {
            let touched = changed(&root.file)
                || base_part.reached.iter().any(changed)
                || has_added_under_root(&added_refs, &root.file);
            if !touched {
                plan.push(None);
                continue;
            }
            let cache_key = root_walk_key(index, root, base_part, substituted, deleted);
            if !cache.contains_key(&cache_key) {
                missing_keys.push(cache_key.clone());
                missing_roots.push(root.clone());
            }
            plan.push(Some(cache_key));
        }
        if !missing_roots.is_empty() {
            let walked = walk_roots_or_serial(&texts, &missing_roots);
            for (cache_key, part) in missing_keys.into_iter().zip(walked) {
                cache.insert(cache_key, part);
            }
        }
        let now = self.assemble_scan(&plan, cache);
        let unreachable = self.unreachable_for(&texts, &now, substituted);
        compare_scans(&self.base_scan, &now, unreachable)
    }

    fn assemble_scan(&self, plan: &[Option<RootWalkKey>], cache: &RootWalkCache) -> Scan {
        let mut now = Scan::default();
        for (index, entry) in plan.iter().enumerate() {
            let chosen = match entry {
                Some(cache_key) => cache.get(cache_key),
                None => self.roots.get(index).map(|(_, base_part)| base_part),
            };
            if let Some(part) = chosen {
                extend_scan(&mut now, part);
            }
        }
        now
    }

    fn unreachable_for(
        &self,
        texts: &Sources,
        now: &Scan,
        substituted: &Files,
    ) -> BTreeSet<Finding<Rule>> {
        texts
            .iter()
            .filter(|(path, source)| {
                if now.reached.contains(*path) {
                    return false;
                }
                if substituted.contains_key(*path) || self.base_scan.reached.contains(*path) {
                    has_tests(source)
                } else {
                    self.base_unreached_tests.contains(*path)
                }
            })
            .map(|(path, _)| Finding::whole_file(path, Rule::Unreachable(path.clone())))
            .collect()
    }

    pub(crate) fn compare_changes(
        &self,
        substituted: &Files,
        deleted: &BTreeSet<String>,
    ) -> BTreeSet<Finding<Rule>> {
        let mut cache = RootWalkCache::new();
        self.compare_changes_cached(substituted, deleted, &mut cache)
    }
}

pub(crate) fn part_unchanged(part: &Scan, changed_paths: &BTreeSet<&str>) -> bool {
    !part
        .reached
        .iter()
        .any(|path| changed_paths.contains(path.as_str()))
}

fn has_added_under_root(added_paths: &[&str], root_file: &str) -> bool {
    let prefix = root_directory_prefix(root_file);
    added_paths.iter().any(|added| match &prefix {
        Some(dir_prefix) => added.starts_with(dir_prefix),
        None => !added.contains('/'),
    })
}

struct ScannedFiles {
    before: Files,
    current: Files,
    findings: BTreeSet<Finding<Rule>>,
    root_scans: RootScans,
}

fn scan_with_listed<T, F>(
    root: &Path,
    commit: &str,
    list_fn: F,
) -> Result<(T, ScannedFiles), String>
where
    T: Send,
    F: FnOnce() -> Result<T, String> + Send,
{
    let (listed_result, files_result) = thread::scope(|scope| {
        let listed = scope.spawn(list_fn);
        let scanned = (|| -> Result<ScannedFiles, String> {
            let before = base_files(root, commit)?;
            let current = current_files(root)?;
            let (findings, root_scans) = try_compare_files_with_roots(&before, &current)?;
            Ok(ScannedFiles {
                before,
                current,
                findings,
                root_scans,
            })
        })();
        let listed_joined = match listed.join() {
            Ok(result) => result,
            Err(_) => Err(String::from("cargo nextest list 스레드가 비정상 종료했다")),
        };
        (listed_joined, scanned)
    });
    Ok((listed_result?, files_result?))
}

struct SourceDiff<'a> {
    changed: BTreeSet<&'a str>,
    added: Vec<&'a str>,
}

fn diff_source_paths<'a>(
    base_texts: &'a BTreeMap<String, String>,
    current_texts: &'a BTreeMap<String, String>,
) -> SourceDiff<'a> {
    let mut changed: BTreeSet<&'a str> = BTreeSet::new();
    let mut added: Vec<&'a str> = Vec::new();
    for (path, text) in base_texts {
        if current_texts.get(path) != Some(text) {
            changed.insert(path.as_str());
        }
    }
    for (path, text) in current_texts {
        match base_texts.get(path) {
            None => {
                changed.insert(path.as_str());
                added.push(path.as_str());
            }
            Some(old) if old != text => {
                changed.insert(path.as_str());
            }
            Some(_) => {}
        }
    }
    SourceDiff { changed, added }
}

fn scan_current_with_reuse(
    base_roots: &[crates::Root],
    base_parts: &[Scan],
    current_texts: &BTreeMap<String, String>,
    current_roots: &[crates::Root],
    diff: &SourceDiff<'_>,
) -> Result<Scan, String> {
    let base_by_root: BTreeMap<&crates::Root, usize> = base_roots
        .iter()
        .enumerate()
        .map(|(index, root)| (root, index))
        .collect();
    let mut dirty_roots = Vec::new();
    let mut dirty_positions = Vec::new();
    let mut reused_indices: Vec<Option<usize>> = Vec::with_capacity(current_roots.len());
    for (position, root) in current_roots.iter().enumerate() {
        let reusable = if has_added_under_root(&diff.added, &root.file) {
            None
        } else {
            base_by_root.get(root).copied().filter(|index| {
                base_parts
                    .get(*index)
                    .is_some_and(|part| part_unchanged(part, &diff.changed))
            })
        };
        reused_indices.push(reusable);
        if reusable.is_none() {
            dirty_roots.push(root.clone());
            dirty_positions.push(position);
        }
    }
    let dirty_parts = parallel_walk_roots(current_texts, &dirty_roots)?;
    let mut dirty_by_position: BTreeMap<usize, Scan> =
        dirty_positions.into_iter().zip(dirty_parts).collect();
    let mut now = Scan::default();
    for (position, reused) in reused_indices.into_iter().enumerate() {
        if let Some(base_index) = reused {
            if let Some(part) = base_parts.get(base_index) {
                merge_scan(&mut now, part.clone());
            }
        } else if let Some(part) = dirty_by_position.remove(&position) {
            merge_scan(&mut now, part);
        }
    }
    Ok(now)
}

fn try_compare_files_with_roots(
    base: &Files,
    current: &Files,
) -> Result<(BTreeSet<Finding<Rule>>, RootScans), String> {
    let base_texts = sources(base);
    let current_texts = sources(current);
    let base_roots = crate_roots(base);
    let current_roots = crate_roots(current);
    let base_parts = parallel_walk_roots(&base_texts, &base_roots)?;
    let diff = diff_source_paths(&base_texts, &current_texts);
    let now = scan_current_with_reuse(
        &base_roots,
        &base_parts,
        &current_texts,
        &current_roots,
        &diff,
    )?;
    let mut before = Scan::default();
    for part in &base_parts {
        merge_scan(&mut before, part.clone());
    }
    let unreachable = unreachable_findings_from_texts(&current_texts, &now);
    let findings = compare_scans(&before, &now, unreachable);
    let root_scans = RootScans::from_parts(base_texts, base_roots, base_parts, before);
    Ok((findings, root_scans))
}

pub(crate) fn try_compare_files(
    base: &Files,
    current: &Files,
) -> Result<(BTreeSet<Finding<Rule>>, Scan), String> {
    let (findings, root_scans) = try_compare_files_with_roots(base, current)?;
    Ok((findings, root_scans.base_scan))
}

fn serial_compare_files(base: &Files, current: &Files) -> (BTreeSet<Finding<Rule>>, Scan) {
    let before = serial_scan_files(base);
    let now = serial_scan_files(current);
    let current_texts = sources(current);
    let unreachable = unreachable_findings_from_texts(&current_texts, &now);
    let findings = compare_scans(&before, &now, unreachable);
    (findings, before)
}

pub(crate) fn compare_files(base: &Files, current: &Files) -> (BTreeSet<Finding<Rule>>, Scan) {
    if let Ok(compared) = try_compare_files(base, current) {
        compared
    } else {
        serial_compare_files(base, current)
    }
}

const ROOT_MANIFEST: &str = "Cargo.toml";

const DEFAULT_MANIFESTS: [(&str, &str); 2] = [
    ("Cargo.toml", "[workspace]\nmembers = [\"crates/domain\"]\n"),
    ("crates/domain/Cargo.toml", "[package]\nname = \"domain\"\n"),
];

fn with_default_manifests(sources: &Sources) -> Files {
    let mut files: Files = sources
        .iter()
        .map(|(path, text)| (path.clone(), text.clone().into_bytes()))
        .collect();
    if !files.contains_key(ROOT_MANIFEST) {
        for (path, text) in DEFAULT_MANIFESTS {
            files.insert(String::from(path), text.as_bytes().to_vec());
        }
    }
    files
}

fn texts(files: &Files) -> Sources {
    files
        .iter()
        .map(|(path, bytes)| (path.clone(), String::from_utf8_lossy(bytes).into_owned()))
        .collect()
}

pub(crate) fn compare_sources(base: &Sources, current: &Sources) -> BTreeSet<Finding<Rule>> {
    serial_compare_files(
        &with_default_manifests(base),
        &with_default_manifests(current),
    )
    .0
}

pub(crate) fn compare_lists(
    base: &BTreeSet<String>,
    current: &BTreeSet<String>,
) -> BTreeSet<Finding<Rule>> {
    let mut findings: BTreeSet<Finding<Rule>> = base
        .difference(current)
        .map(|name| Finding::whole_file(LIST_LABEL, Rule::NotListed(name.clone())))
        .collect();
    if current.len() < base.len() {
        findings.insert(Finding::whole_file(
            LIST_LABEL,
            Rule::CountDecreased {
                base: base.len(),
                current: current.len(),
            },
        ));
    }
    findings
}

fn split_nul(bytes: &[u8]) -> impl Iterator<Item = String> + '_ {
    bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
}

pub(crate) fn current_files(root: &Path) -> Result<Files, String> {
    let mut files = Files::new();
    for path in crate::git_base::listed_paths(root)? {
        if !is_test_diff_path(&path) {
            continue;
        }
        let full = root.join(&path);
        let kind = fs::symlink_metadata(&full);
        if kind.is_ok_and(|metadata| metadata.is_file()) {
            let bytes = fs::read(&full).map_err(|error| format!("{}: {error}", full.display()))?;
            files.insert(path, bytes);
        }
    }
    Ok(files)
}

fn batch_read(root: &Path, objects: &[(String, String)]) -> Result<Files, String> {
    if objects.is_empty() {
        return Ok(Files::new());
    }
    let mut command = git(root);
    command
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("git cat-file: {error}"))?;
    let names: Vec<&str> = objects.iter().map(|(object, _)| object.as_str()).collect();
    let request = format!("{}\n", names.join("\n"));
    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| String::from("git cat-file: 입력을 열지 못했다"))?;
    let writer = thread::spawn(move || input.write_all(request.as_bytes()));
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .ok_or_else(|| String::from("git cat-file: 출력을 열지 못했다"))?
        .read_to_end(&mut bytes)
        .map_err(|error| format!("git cat-file: {error}"))?;
    writer
        .join()
        .map_err(|panic| format!("git cat-file: 입력 스레드가 멈췄다: {panic:?}"))?
        .map_err(|error| format!("git cat-file: {error}"))?;
    let status = child
        .wait()
        .map_err(|error| format!("git cat-file: {error}"))?;
    if !status.success() {
        return Err(format!("git cat-file: {status}"));
    }
    let mut files = Files::new();
    let mut rest = bytes.as_slice();
    for (_, path) in objects {
        let header_end = rest
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or_else(|| String::from("git cat-file: 머리줄이 없다"))?;
        let (header, after) = rest
            .split_at_checked(header_end)
            .ok_or_else(|| String::from("git cat-file: 머리줄이 잘렸다"))?;
        let size: usize = String::from_utf8_lossy(header)
            .rsplit(' ')
            .next()
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| format!("git cat-file: {path}의 크기를 읽지 못했다"))?;
        let (body, remainder) = after
            .get(1..)
            .and_then(|body_start| body_start.split_at_checked(size))
            .ok_or_else(|| format!("git cat-file: {path}의 내용이 잘렸다"))?;
        files.insert(path.clone(), body.to_vec());
        rest = remainder.get(1..).unwrap_or(&[]);
    }
    Ok(files)
}

pub(crate) fn base_files(root: &Path, commit: &str) -> Result<Files, String> {
    let mut listing = git(root);
    listing.args(["ls-tree", "-r", "-z", "--full-tree", commit]);
    let objects: Vec<(String, String)> = split_nul(&output(listing, "ls-tree")?)
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            let mut fields = meta.split(' ');
            let mode = fields.next()?;
            let kind = fields.next()?;
            let object = fields.next()?;
            (kind == "blob" && mode != SYMLINK_MODE && is_test_diff_path(path))
                .then(|| (String::from(object), String::from(path)))
        })
        .collect();
    batch_read(root, &objects)
}

pub(crate) fn check(root: &Path, base: &str) -> Result<BTreeSet<Finding<Rule>>, String> {
    check_for(root, base, crate::git_base::BaseUse::Ancestor)
}

pub(crate) const LINUX_EXCLUSIONS_FILE: &str = "harness/ci/linux/exclusions.json";
pub(crate) const XTASK_PACKAGE: &str = "xtask";
pub(crate) const MACOS_CACHE_ANCHOR_PACKAGES: [&str; 1] = ["domain"];

fn workspace_members(root: &Path) -> Result<BTreeSet<String>, String> {
    let metadata = cargo_metadata::MetadataCommand::new()
        .manifest_path(root.join(ROOT_MANIFEST))
        .no_deps()
        .other_options(vec![String::from("--locked")])
        .exec()
        .map_err(|error| format!("cargo metadata: {error}"))?;
    Ok(metadata
        .workspace_packages()
        .into_iter()
        .map(|package| package.name.to_string())
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxListPlan {
    pub(crate) excluded_for_workspace: Vec<String>,
    pub(crate) run_workspace: bool,
    pub(crate) run_xtask: bool,
}

pub(crate) fn linux_list_plan(
    members: &BTreeSet<String>,
    excluded: &BTreeSet<String>,
) -> LinuxListPlan {
    let run_xtask = members.contains(XTASK_PACKAGE) && !excluded.contains(XTASK_PACKAGE);
    let mut excluded_for_workspace: Vec<String> = excluded
        .iter()
        .filter(|package| members.contains(*package))
        .cloned()
        .collect();
    if run_xtask {
        excluded_for_workspace.push(String::from(XTASK_PACKAGE));
    }
    let excluded_set: BTreeSet<&str> = excluded_for_workspace.iter().map(String::as_str).collect();
    let run_workspace = members
        .iter()
        .any(|package| !excluded_set.contains(package.as_str()));
    LinuxListPlan {
        excluded_for_workspace,
        run_workspace,
        run_xtask,
    }
}

pub(crate) fn macos_list_packages(
    members: &BTreeSet<String>,
    macos_crates: &BTreeSet<String>,
    unified_packages: &[String],
) -> Vec<String> {
    if !macos_crates.iter().any(|package| members.contains(package)) {
        return Vec::new();
    }
    unified_packages
        .iter()
        .filter(|package| members.contains(*package))
        .cloned()
        .collect()
}

pub(crate) fn linux_excluded_crates(root: &Path) -> Result<BTreeSet<String>, String> {
    let text = read_text(&root.join(LINUX_EXCLUSIONS_FILE))?;
    let parsed: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("{LINUX_EXCLUSIONS_FILE}: {error}"))?;
    let crates = parsed
        .get("crates")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| format!("{LINUX_EXCLUSIONS_FILE}: crates 배열이 없다"))?;
    let mut excluded = BTreeSet::new();
    for entry in crates {
        let name = entry
            .get("name")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| format!("{LINUX_EXCLUSIONS_FILE}: crate 이름이 비어 있다"))?;
        excluded.insert(String::from(name));
    }
    Ok(excluded)
}

pub(crate) fn linux_excluded_test_packages(root: &Path) -> Result<BTreeSet<String>, String> {
    let text = read_text(&root.join(LINUX_EXCLUSIONS_FILE))?;
    let parsed: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("{LINUX_EXCLUSIONS_FILE}: {error}"))?;
    let tests = parsed
        .get("tests")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| format!("{LINUX_EXCLUSIONS_FILE}: tests 배열이 없다"))?;
    let mut packages = BTreeSet::new();
    for entry in tests {
        let name = entry
            .get("package")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| format!("{LINUX_EXCLUSIONS_FILE}: test package 이름이 비어 있다"))?;
        packages.insert(String::from(name));
    }
    Ok(packages)
}

pub(crate) fn macos_unified_packages(root: &Path) -> Result<Vec<String>, String> {
    let mut packages = linux_excluded_crates(root)?;
    packages.extend(linux_excluded_test_packages(root)?);
    packages.extend(MACOS_CACHE_ANCHOR_PACKAGES.into_iter().map(String::from));
    Ok(packages.into_iter().collect())
}

fn belongs_to_package(test_id: &str, package: &str) -> bool {
    test_id.starts_with(&format!("{package} ")) || test_id.starts_with(&format!("{package}::"))
}

pub(crate) fn check_for(
    root: &Path,
    base: &str,
    base_use: crate::git_base::BaseUse,
) -> Result<BTreeSet<Finding<Rule>>, String> {
    let commit = crate::git_base::resolve_base_for(root, base, base_use)?;
    let (listed, mut scanned) = scan_with_listed(root, &commit, || list_tests(root, &[], None))?;
    let expected: BTreeSet<String> = scanned
        .root_scans
        .base_scan()
        .tests
        .keys()
        .cloned()
        .collect();
    scanned.findings.extend(compare_lists(&expected, &listed));
    approval::apply_for_base_with_scans(
        (root, &commit),
        (&scanned.before, &scanned.current, Some(&scanned.root_scans)),
        scanned.findings,
        base_use,
    )
}

pub(crate) fn check_for_linux(
    root: &Path,
    base: &str,
    base_use: crate::git_base::BaseUse,
) -> Result<BTreeSet<Finding<Rule>>, String> {
    let commit = crate::git_base::resolve_base_for(root, base, base_use)?;
    let excluded = linux_excluded_crates(root)?;
    let members = workspace_members(root)?;
    let plan = linux_list_plan(&members, &excluded);
    let (listed, mut scanned) = scan_with_listed(root, &commit, || {
        let mut items = BTreeSet::new();
        if plan.run_workspace {
            items.extend(list_tests_excluding(
                root,
                &plan.excluded_for_workspace,
                None,
            )?);
        }
        if plan.run_xtask {
            items.extend(list_tests(root, &[String::from(XTASK_PACKAGE)], None)?);
        }
        Ok(items)
    })?;
    let expected: BTreeSet<String> = scanned
        .root_scans
        .base_scan()
        .tests
        .keys()
        .filter(|id| !excluded.iter().any(|pkg| belongs_to_package(id, pkg)))
        .cloned()
        .collect();
    scanned.findings.extend(compare_lists(&expected, &listed));
    approval::apply_for_base_with_scans(
        (root, &commit),
        (&scanned.before, &scanned.current, Some(&scanned.root_scans)),
        scanned.findings,
        base_use,
    )
}

pub(crate) fn parse_selected_arguments(
    arguments: &[String],
) -> Result<(Vec<String>, Vec<String>), String> {
    let mut packages = Vec::new();
    let mut cargo_config = Vec::new();
    let mut index = 0_usize;
    while let Some(arg) = arguments.get(index) {
        if arg == "--config" {
            let Some(value) = arguments.get(index.saturating_add(1)) else {
                return Err(String::from("test-diff-selected: --config 값이 없다"));
            };
            cargo_config.push(value.clone());
            index = index.saturating_add(2);
        } else {
            packages.push(arg.clone());
            index = index.saturating_add(1);
        }
    }
    Ok((packages, cargo_config))
}

pub(crate) fn check_fast_with_config(
    root: &Path,
    base: &str,
    base_use: crate::git_base::BaseUse,
    packages: &[String],
    cargo_config: &[String],
) -> Result<BTreeSet<Finding<Rule>>, String> {
    let commit = crate::git_base::resolve_base_for(root, base, base_use)?;
    let (listed_opt, mut scanned) = scan_with_listed(root, &commit, || {
        if packages.is_empty() {
            Ok(None)
        } else {
            list_tests_with_config(root, packages, None, cargo_config).map(Some)
        }
    })?;
    if let Some(listed) = listed_opt {
        let expected = scanned
            .root_scans
            .base_scan()
            .tests
            .keys()
            .filter(|id| {
                packages.iter().any(|package| {
                    id.starts_with(&format!("{package} "))
                        || id.starts_with(&format!("{package}::"))
                })
            })
            .cloned()
            .collect();
        scanned.findings.extend(compare_lists(&expected, &listed));
    }
    approval::apply_for_base_with_scans(
        (root, &commit),
        (&scanned.before, &scanned.current, Some(&scanned.root_scans)),
        scanned.findings,
        base_use,
    )
}

pub(crate) fn check_fast(
    root: &Path,
    base: &str,
    base_use: crate::git_base::BaseUse,
    packages: &[String],
) -> Result<BTreeSet<Finding<Rule>>, String> {
    check_fast_with_config(root, base, base_use, packages, &[])
}

pub(crate) fn bundle_command(arguments: &[String]) -> ExitCode {
    bundle::command::command(arguments)
}

pub(crate) fn selected_command(
    base: &str,
    arguments: &[String],
    base_use: crate::git_base::BaseUse,
) -> ExitCode {
    report("test-diff", {
        let parsed = parse_selected_arguments(arguments);
        match parsed {
            Ok((packages, cargo_config)) => match workspace_root() {
                Ok(root) if cargo_config.is_empty() => check_fast(&root, base, base_use, &packages),
                Ok(root) => check_fast_with_config(&root, base, base_use, &packages, &cargo_config),
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        }
    })
}

fn existed_at_base(base_files: &Files, base: &Scan, finding: &Finding<Rule>) -> bool {
    match &finding.rule {
        Rule::Removed(id) | Rule::Modified(id) => base.tests.contains_key(id),
        Rule::SupportRemoved(_) | Rule::SupportModified(_) | Rule::Shadowing(_) => base
            .modules
            .get(&finding.path)
            .is_some_and(|record| record.testing),
        Rule::Unreachable(path) => base_files.contains_key(path),
        Rule::NotListed(_) | Rule::CountDecreased { .. } => true,
    }
}

pub(crate) fn commit_changes(
    root: &Path,
    base: &str,
    parent: &str,
    commit: &str,
) -> Result<BTreeSet<Finding<Rule>>, String> {
    let named: Vec<&str> = [base, parent, commit]
        .into_iter()
        .filter(|name| !crate::git_base::is_commit_id(name))
        .collect();
    if !named.is_empty() {
        return Err(format!(
            "test-changes는 40자리 커밋 ID만 받는다: {}",
            named.join(", ")
        ));
    }
    let at_base = base_files(root, base)?;
    let existing = try_scan(&at_base)?;
    let before = texts(&base_files(root, parent)?);
    let after = texts(&base_files(root, commit)?);
    Ok(compare_sources(&before, &after)
        .into_iter()
        .filter(|finding| existed_at_base(&at_base, &existing, finding))
        .collect())
}

pub(crate) fn changes_command(arguments: &[String]) -> ExitCode {
    report(
        "test-changes",
        match arguments {
            [root, base, parent, commit] => commit_changes(Path::new(root), base, parent, commit),
            _ => Err(String::from(
                "사용법: xtask test-changes <저장소> <기준 커밋> <부모 커밋> <커밋>",
            )),
        },
    )
}

pub(crate) fn check_for_macos(
    root: &Path,
    base: &str,
    base_use: crate::git_base::BaseUse,
) -> Result<BTreeSet<Finding<Rule>>, String> {
    let commit = crate::git_base::resolve_base_for(root, base, base_use)?;
    let macos_crates = linux_excluded_crates(root)?;
    let members = workspace_members(root)?;
    let unified_packages = macos_unified_packages(root)?;
    let packages_to_list = macos_list_packages(&members, &macos_crates, &unified_packages);
    let (listed_opt, mut scanned) = scan_with_listed(root, &commit, || {
        if packages_to_list.is_empty() {
            Ok(None)
        } else {
            list_tests(root, &packages_to_list, None).map(Some)
        }
    })?;
    let expected: BTreeSet<String> = scanned
        .root_scans
        .base_scan()
        .tests
        .keys()
        .filter(|id| macos_crates.iter().any(|pkg| belongs_to_package(id, pkg)))
        .cloned()
        .collect();
    let listed: BTreeSet<String> = match listed_opt {
        Some(items) => items
            .into_iter()
            .filter(|id| macos_crates.iter().any(|pkg| belongs_to_package(id, pkg)))
            .collect(),
        None => BTreeSet::new(),
    };
    scanned.findings.extend(compare_lists(&expected, &listed));
    approval::apply_for_base_with_scans(
        (root, &commit),
        (&scanned.before, &scanned.current, Some(&scanned.root_scans)),
        scanned.findings,
        base_use,
    )
}

pub(crate) fn command(arguments: &[String], base_use: crate::git_base::BaseUse) -> ExitCode {
    report(
        "test-diff",
        match arguments {
            [base] => workspace_root().and_then(|root| match base_use {
                crate::git_base::BaseUse::Ancestor => check(&root, base),
                crate::git_base::BaseUse::Commit => check_for(&root, base, base_use),
            }),
            [base, flag] if flag == "--linux-only" => {
                workspace_root().and_then(|root| check_for_linux(&root, base, base_use))
            }
            [base, flag] if flag == "--macos-only" => {
                workspace_root().and_then(|root| check_for_macos(&root, base, base_use))
            }
            _ => Err(String::from(
                "사용법: xtask test-diff <HEAD|커밋 ID> [--linux-only|--macos-only]",
            )),
        },
    )
}
