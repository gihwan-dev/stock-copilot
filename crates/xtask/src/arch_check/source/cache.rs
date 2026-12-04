use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::RwLock;

use proc_macro2::TokenStream;

use super::super::rules::SourceRules;
use super::super::{CrateName, Finding};
use super::SourceFile;

const PARSED_TEXT_BUDGET: usize = 1 << 21;

pub(super) struct Parsed {
    pub(super) file: Option<syn::File>,
    pub(super) stream: Option<TokenStream>,
}

struct ParsedEntry {
    text: String,
    parsed: Parsed,
}

#[derive(Default)]
pub(super) struct ParsedCache {
    entries: BTreeMap<PathBuf, ParsedEntry>,
    held: usize,
}

#[derive(Debug, Clone)]
pub(super) struct Scan {
    pub(super) findings: BTreeSet<Finding>,
    pub(super) file: Option<SourceFile>,
}

#[derive(PartialEq, Eq)]
pub(super) struct ScanKey {
    pub(super) root: PathBuf,
    pub(super) crate_name: CrateName,
    pub(super) source_aliases: BTreeMap<String, Vec<String>>,
    pub(super) bytes: Vec<u8>,
}

struct Generation {
    rules: SourceRules,
    scans: BTreeMap<PathBuf, (ScanKey, Scan)>,
}

struct SharedScans {
    rules: Option<SourceRules>,
    scans: BTreeMap<PathBuf, (ScanKey, Scan)>,
}

#[derive(Default)]
enum Tier {
    Shared,
    #[default]
    Local,
}

#[derive(Default)]
pub(super) struct ScanCache {
    local: Option<Generation>,
    tier: Tier,
}

#[derive(PartialEq, Eq)]
pub(super) struct SurfaceKey {
    pub(super) root: PathBuf,
    pub(super) schema_names: BTreeSet<String>,
    pub(super) source_aliases: BTreeMap<String, Vec<String>>,
    pub(super) texts: Vec<(PathBuf, String)>,
}

type Surfaces = BTreeMap<PathBuf, (SurfaceKey, BTreeSet<Finding>)>;

#[derive(Default)]
pub(super) struct SourceCache {
    pub(super) parsed: ParsedCache,
    pub(super) scans: ScanCache,
}

static SHARED_SCANS: RwLock<SharedScans> = RwLock::new(SharedScans {
    rules: None,
    scans: BTreeMap::new(),
});

static SHARED_SURFACES: RwLock<Surfaces> = RwLock::new(BTreeMap::new());

thread_local! {
    static SOURCE_CACHE: Cell<SourceCache> = const {
        Cell::new(SourceCache {
            parsed: ParsedCache {
                entries: BTreeMap::new(),
                held: 0,
            },
            scans: ScanCache {
                local: None,
                tier: Tier::Local,
            },
        })
    };
}

pub(super) fn with_cache<R>(work: impl FnOnce(&mut SourceCache) -> R) -> R {
    let mut cache = SOURCE_CACHE.take();
    let result = work(&mut cache);
    SOURCE_CACHE.set(cache);
    result
}

impl Parsed {
    pub(super) fn new(text: &str) -> Self {
        let stream = TokenStream::from_str(text).ok();
        let file = if text.starts_with('\u{feff}') || text.starts_with("#!") {
            syn::parse_file(text).ok()
        } else {
            stream
                .as_ref()
                .and_then(|tokens| syn::parse2::<syn::File>(tokens.clone()).ok())
        };
        Self { file, stream }
    }
}

impl ParsedCache {
    pub(super) fn cached(&self, path: &Path, text: &str) -> Option<&Parsed> {
        self.entries
            .get(path)
            .filter(|entry| entry.text == text)
            .map(|entry| &entry.parsed)
    }

    pub(super) fn remember(&mut self, path: &Path, text: &str) -> Option<&Parsed> {
        if self.cached(path, text).is_none() {
            let replaced = self.entries.get(path).map_or(0, |entry| entry.text.len());
            let held = self
                .held
                .saturating_sub(replaced)
                .saturating_add(text.len());
            if held > PARSED_TEXT_BUDGET {
                return None;
            }
            self.held = held;
            self.entries.insert(
                path.to_path_buf(),
                ParsedEntry {
                    text: String::from(text),
                    parsed: Parsed::new(text),
                },
            );
        }
        self.cached(path, text)
    }
}

fn claims_shared(rules: &SourceRules) -> Option<()> {
    let sharing = SHARED_SCANS
        .read()
        .ok()
        .map(|shared| shared.rules.as_ref().map(|owner| owner == rules));
    if let Some(owned) = sharing? {
        return owned.then_some(());
    }
    let mut shared = SHARED_SCANS.write().ok()?;
    let owner = shared.rules.get_or_insert_with(|| rules.clone());
    (owner == rules).then_some(())
}

impl ScanCache {
    pub(super) fn select(&mut self, rules: &SourceRules) {
        if claims_shared(rules).is_some() {
            self.tier = Tier::Shared;
            return;
        }
        self.tier = Tier::Local;
        if self
            .local
            .as_ref()
            .is_none_or(|generation| generation.rules != *rules)
        {
            self.local = Some(Generation {
                rules: rules.clone(),
                scans: BTreeMap::new(),
            });
        }
    }

    pub(super) fn lookup(&self, path: &Path, key: &ScanKey) -> Option<Scan> {
        let found = |scans: &BTreeMap<PathBuf, (ScanKey, Scan)>| {
            scans
                .get(path)
                .filter(|(stored, _)| stored == key)
                .map(|(_, scan)| scan.clone())
        };
        match self.tier {
            Tier::Shared => found(&SHARED_SCANS.read().ok()?.scans),
            Tier::Local => found(&self.local.as_ref()?.scans),
        }
    }

    pub(super) fn store(&mut self, path: &Path, key: ScanKey, scan: Scan) {
        let entry = (key, scan);
        match self.tier {
            Tier::Shared => {
                if let Ok(mut shared) = SHARED_SCANS.write() {
                    shared.scans.insert(path.to_path_buf(), entry);
                }
            }
            Tier::Local => {
                if let Some(generation) = self.local.as_mut() {
                    generation.scans.insert(path.to_path_buf(), entry);
                }
            }
        }
    }
}

pub(super) fn surface_lookup(directory: &Path, key: &SurfaceKey) -> Option<BTreeSet<Finding>> {
    SHARED_SURFACES
        .read()
        .ok()?
        .get(directory)
        .filter(|(stored, _)| stored == key)
        .map(|(_, findings)| findings.clone())
}

pub(super) fn surface_store(directory: &Path, key: SurfaceKey, findings: BTreeSet<Finding>) {
    if let Ok(mut surfaces) = SHARED_SURFACES.write() {
        surfaces.insert(directory.to_path_buf(), (key, findings));
    }
}
