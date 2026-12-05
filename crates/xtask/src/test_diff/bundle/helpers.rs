use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::test_diff::modules::{Expansion, Scan};

use super::retire::{UseShape, use_bindings};

const FUNCTION_KIND: &str = "fn";
const USE_KIND: &str = "use";
const CHAIN_ARROW: &str = " → ";
const PATH_SEPARATOR: &str = "::";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Helper {
    module: String,
    name: String,
}

impl Helper {
    fn support_id(&self) -> String {
        format!(
            "{}{PATH_SEPARATOR}{FUNCTION_KIND} {}",
            self.module, self.name
        )
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Reach {
    chains: Vec<Vec<Helper>>,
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
    match use_bindings(name) {
        UseShape::Exact(bindings) => bindings.into_iter().map(|(_, bound)| bound).collect(),
        UseShape::Ambiguous => Vec::new(),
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

pub(super) fn reach(scan: &Scan, test: &str, integration: &BTreeSet<String>) -> Reach {
    let table = followable(scan, test, integration);
    let mut queue: VecDeque<Vec<Helper>> = VecDeque::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut found = Reach::default();
    for name in scan.test_calls.get(test).into_iter().flatten() {
        if let Some(helper) = table.get(name)
            && seen.insert(name.clone())
        {
            queue.push_back(vec![helper.clone()]);
        }
    }
    while let Some(chain) = queue.pop_front() {
        let called = chain
            .last()
            .and_then(|last| scan.support_calls.get(&last.support_id()));
        for name in called.into_iter().flatten() {
            if let Some(helper) = table.get(name)
                && seen.insert(name.clone())
            {
                let mut longer = chain.clone();
                longer.push(helper.clone());
                queue.push_back(longer);
            }
        }
        found.chains.push(chain);
    }
    found
}

impl Reach {
    pub(super) fn chain_for(&self, scan: &Scan, name: &str) -> Option<&[Helper]> {
        self.chains
            .iter()
            .find(|chain| {
                chain.last().is_some_and(|last| {
                    scan.support_identifiers
                        .get(&last.support_id())
                        .is_some_and(|names| names.contains(name))
                })
            })
            .map(Vec::as_slice)
    }

    pub(super) fn names(&self, scan: &Scan) -> BTreeSet<String> {
        self.chains
            .iter()
            .filter_map(|chain| chain.last())
            .filter_map(|last| scan.support_identifiers.get(&last.support_id()))
            .flatten()
            .cloned()
            .collect()
    }
}

pub(super) fn chain_label(chain: &[Helper]) -> String {
    chain
        .iter()
        .map(|helper| helper.name.as_str())
        .collect::<Vec<_>>()
        .join(CHAIN_ARROW)
}

pub(super) fn remaining<'chain>(head: &Scan, chain: &'chain [Helper]) -> Vec<&'chain str> {
    chain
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
