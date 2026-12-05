use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::test_diff::modules::{Expansion, Locals, Scan};

use super::retire::{Imports, UseShape, named_bindings, use_bindings};

const FUNCTION_KIND: &str = "fn";
const USE_KIND: &str = "use";
const CHAIN_ARROW: &str = " → ";
const CHAIN_SEPARATOR: &str = ", ";
const PATH_SEPARATOR: &str = "::";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Helper {
    module: String,
    name: String,
}

impl Helper {
    pub(super) fn module(&self) -> &str {
        &self.module
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    fn support_id(&self) -> String {
        format!(
            "{}{PATH_SEPARATOR}{FUNCTION_KIND} {}",
            self.module, self.name
        )
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Reach {
    helpers: BTreeMap<String, Helper>,
    roots: BTreeSet<String>,
    edges: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coverage {
    Whole,
    Scoped,
}

pub(super) fn test_under(test: &str, binary: &str, prefix: &str) -> bool {
    test.split_once(' ').is_some_and(|(owner, path)| {
        owner == binary
            && (prefix.is_empty() || path.starts_with(&format!("{prefix}{PATH_SEPARATOR}")))
    })
}

pub(super) fn scope_prefix(
    module: &str,
    base_tests: &BTreeSet<&str>,
    integration: &BTreeSet<String>,
) -> Option<String> {
    let (binary, path) = module.split_once(' ')?;
    let segments: Vec<&str> = path
        .split(PATH_SEPARATOR)
        .filter(|part| !part.is_empty())
        .collect();
    let lowest = usize::from(!integration.contains(binary));
    (lowest..=segments.len()).rev().find_map(|depth| {
        let prefix = segments
            .get(..depth)
            .map_or_else(String::new, |parts| parts.join(PATH_SEPARATOR));
        base_tests
            .iter()
            .any(|test| test_under(test, binary, &prefix))
            .then_some(prefix)
    })
}

fn coverage(binary: &str, integration: &BTreeSet<String>) -> Coverage {
    if integration.contains(binary) {
        Coverage::Whole
    } else {
        Coverage::Scoped
    }
}

fn in_scope(
    scan: &Scan,
    module: &str,
    test: &str,
    base_tests: &BTreeSet<&str>,
    integration: &BTreeSet<String>,
) -> bool {
    let (Some((owner, _)), Some((binary, path))) = (module.split_once(' '), test.split_once(' '))
    else {
        return false;
    };
    let test_module = format!(
        "{binary} {}",
        path.rsplit_once(PATH_SEPARATOR)
            .map_or("", |(parent, _)| parent)
    );
    let file = scan.module_files.get(module);
    if owner != binary || file.is_none() || file != scan.module_files.get(&test_module) {
        return false;
    }
    match coverage(binary, integration) {
        Coverage::Whole => true,
        Coverage::Scoped => {
            scan.modules
                .get(module)
                .is_some_and(|record| record.testing)
                && scope_prefix(module, base_tests, integration)
                    .is_some_and(|prefix| test_under(test, binary, &prefix))
        }
    }
}

fn test_names(base_tests: &BTreeSet<&str>, binary: &str) -> BTreeSet<String> {
    base_tests
        .iter()
        .filter_map(|test| test.split_once(' '))
        .filter(|(owner, _)| *owner == binary)
        .filter_map(|(_, path)| path.rsplit(PATH_SEPARATOR).next())
        .map(String::from)
        .collect()
}

fn other_names(kind: &str, name: &str) -> Vec<String> {
    if kind != USE_KIND {
        return vec![String::from(name)];
    }
    match named_bindings(name) {
        Imports::Named(names) => names.into_iter().collect(),
        Imports::Unknown => Vec::new(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Hidden {
    Names(BTreeSet<String>),
    Everything,
}

impl Hidden {
    fn of(locals: Option<&Locals>) -> Self {
        let Some(found) = locals else {
            return Self::Names(BTreeSet::new());
        };
        let mut names = found.functions.clone();
        for tree in &found.uses {
            match use_bindings(tree) {
                UseShape::Exact(bound) => names.extend(bound.into_iter().map(|(_, name)| name)),
                UseShape::Ambiguous => return Self::Everything,
            }
        }
        Self::Names(names)
    }

    fn hides(&self, name: &str) -> bool {
        match self {
            Self::Names(names) => names.contains(name),
            Self::Everything => true,
        }
    }
}

fn followable(scan: &Scan, test: &str, integration: &BTreeSet<String>) -> BTreeMap<String, Helper> {
    let base_tests: BTreeSet<&str> = scan.tests.keys().map(String::as_str).collect();
    let Some((binary, _)) = test.split_once(' ') else {
        return BTreeMap::new();
    };
    let mut functions: BTreeMap<String, Vec<(String, Vec<Expansion>)>> = BTreeMap::new();
    let mut others = test_names(&base_tests, binary);
    let scoped = scan
        .modules
        .iter()
        .filter(|(module, _)| in_scope(scan, module, test, &base_tests, integration));
    for (module, record) in scoped {
        for (kind, name) in record.support.keys() {
            if kind == FUNCTION_KIND {
                let sites = scan
                    .support_sites
                    .get(&format!("{module}{PATH_SEPARATOR}{kind} {name}"))
                    .map_or_else(Vec::new, Clone::clone);
                functions
                    .entry(name.clone())
                    .or_default()
                    .push((module.clone(), sites));
            } else {
                others.extend(other_names(kind, name));
            }
        }
    }
    functions
        .into_iter()
        .filter(|(name, _)| !others.contains(name))
        .filter_map(|(name, found)| match found.as_slice() {
            [(module, sites)] if sites.as_slice() == [Expansion::Direct] => Some((
                name.clone(),
                Helper {
                    module: module.clone(),
                    name,
                },
            )),
            _ => None,
        })
        .collect()
}

impl Reach {
    fn add(&mut self, helper: &Helper, queue: &mut VecDeque<String>) {
        if self
            .helpers
            .insert(helper.name.clone(), helper.clone())
            .is_none()
        {
            queue.push_back(helper.name.clone());
        }
    }

    fn targets<'reach>(&'reach self, scan: &Scan, symbol: &str) -> BTreeSet<&'reach str> {
        self.helpers
            .iter()
            .filter(|(_, helper)| {
                scan.support_identifiers
                    .get(&helper.support_id())
                    .is_some_and(|names| names.contains(symbol))
            })
            .map(|(name, _)| name.as_str())
            .collect()
    }

    fn leading<'reach>(&'reach self, targets: &BTreeSet<&'reach str>) -> BTreeSet<&'reach str> {
        let mut leads: BTreeSet<&'reach str> = targets.clone();
        loop {
            let added: Vec<&'reach str> = self
                .edges
                .iter()
                .filter(|(from, callees)| {
                    !leads.contains(from.as_str())
                        && callees.iter().any(|callee| leads.contains(callee.as_str()))
                })
                .map(|(from, _)| from.as_str())
                .collect();
            if added.is_empty() {
                return leads;
            }
            leads.extend(added);
        }
    }

    fn walk<'reach>(
        &'reach self,
        path: &mut Vec<&'reach str>,
        targets: &BTreeSet<&str>,
        leads: &BTreeSet<&str>,
        chains: &mut Vec<Vec<&'reach Helper>>,
    ) {
        let Some(last) = path.last().copied() else {
            return;
        };
        if targets.contains(last) {
            chains.push(
                path.iter()
                    .filter_map(|name| self.helpers.get(*name))
                    .collect(),
            );
        }
        for callee in self.edges.get(last).into_iter().flatten() {
            if leads.contains(callee.as_str()) && !path.contains(&callee.as_str()) {
                path.push(callee.as_str());
                self.walk(path, targets, leads, chains);
                path.pop();
            }
        }
    }

    pub(super) fn chains_for(&self, scan: &Scan, symbol: &str) -> Vec<Vec<&Helper>> {
        let targets = self.targets(scan, symbol);
        let leads = self.leading(&targets);
        let mut chains = Vec::new();
        for root in &self.roots {
            if leads.contains(root.as_str()) {
                let mut path = vec![root.as_str()];
                self.walk(&mut path, &targets, &leads, &mut chains);
            }
        }
        chains
    }

    pub(super) fn names(&self, scan: &Scan) -> BTreeSet<String> {
        self.helpers
            .values()
            .filter_map(|helper| scan.support_identifiers.get(&helper.support_id()))
            .flatten()
            .cloned()
            .collect()
    }
}

pub(super) fn reach(scan: &Scan, test: &str, integration: &BTreeSet<String>) -> Reach {
    let table = followable(scan, test, integration);
    let mut found = Reach::default();
    let mut queue: VecDeque<String> = VecDeque::new();
    let in_test = Hidden::of(scan.test_locals.get(test));
    let direct = scan.test_calls.get(test).into_iter().flatten();
    for helper in direct
        .filter(|name| !in_test.hides(name))
        .filter_map(|name| table.get(name))
    {
        found.roots.insert(helper.name.clone());
        found.add(helper, &mut queue);
    }
    while let Some(name) = queue.pop_front() {
        let Some(id) = found.helpers.get(&name).map(Helper::support_id) else {
            continue;
        };
        let in_helper = Hidden::of(scan.support_locals.get(&id));
        let called = scan.support_calls.get(&id).into_iter().flatten();
        for helper in called
            .filter(|callee| !in_helper.hides(callee))
            .filter_map(|callee| table.get(callee))
        {
            found
                .edges
                .entry(name.clone())
                .or_default()
                .insert(helper.name.clone());
            found.add(helper, &mut queue);
        }
    }
    found
}

pub(super) fn chains_label(chains: &[Vec<&Helper>]) -> String {
    chains
        .iter()
        .map(|chain| {
            chain
                .iter()
                .map(|helper| helper.name.as_str())
                .collect::<Vec<_>>()
                .join(CHAIN_ARROW)
        })
        .collect::<Vec<_>>()
        .join(CHAIN_SEPARATOR)
}

pub(super) fn involved<'reach>(chains: &[Vec<&'reach Helper>]) -> Vec<&'reach Helper> {
    let mut found: BTreeMap<&str, &Helper> = BTreeMap::new();
    for helper in chains.iter().flatten() {
        found.insert(helper.name.as_str(), helper);
    }
    found.into_values().collect()
}

pub(super) fn remaining<'reach>(head: &Scan, helpers: &[&'reach Helper]) -> Vec<&'reach str> {
    helpers
        .iter()
        .filter(|helper| {
            head.modules.get(&helper.module).is_some_and(|record| {
                record
                    .support
                    .contains_key(&(String::from(FUNCTION_KIND), helper.name.clone()))
            })
        })
        .map(|helper| helper.name.as_str())
        .collect()
}
