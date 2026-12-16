use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::toss_records::{Guard, OutFile, Overlap, WriteMode, key_of, trade_time};

const STATE_FILE: &str = "state.json";
const LABEL_FILE: &str = "accounts.json";
const LABEL_VERSION: u32 = 1;
const LABELLED_FILES: [OutFile; 5] = [
    OutFile::CurrentHoldings,
    OutFile::HoldingSnapshot,
    OutFile::Account,
    OutFile::Transaction,
    OutFile::TransactionCancel,
];
const STATE_VERSION: u32 = 1;
const DIR_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileState {
    length: u64,
    keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StateDocument {
    version: u32,
    files: BTreeMap<String, FileState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StoreFailure;

impl From<io::Error> for StoreFailure {
    fn from(_error: io::Error) -> Self {
        Self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Counts {
    pub(crate) added: usize,
    pub(crate) present: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Completeness {
    Whole,
    Partial,
}

#[derive(Debug)]
pub(crate) struct Store {
    dir: PathBuf,
    files: BTreeMap<String, FileState>,
    repaired: BTreeMap<OutFile, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prune {
    pub(crate) account: String,
    pub(crate) from: String,
    pub(crate) keep: BTreeSet<String>,
    pub(crate) guards: Vec<Guard>,
}

pub(crate) fn prepare_dir(dir: &Path) -> Result<(), StoreFailure> {
    DirBuilder::new()
        .recursive(true)
        .mode(DIR_MODE)
        .create(dir)?;
    let metadata = fs::symlink_metadata(dir)?;
    if metadata.is_dir() {
        Ok(())
    } else {
        Err(StoreFailure)
    }
}

fn read_state(dir: &Path) -> BTreeMap<String, FileState> {
    fs::read_to_string(dir.join(STATE_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<StateDocument>(&text).ok())
        .filter(|document| document.version == STATE_VERSION)
        .map_or_else(BTreeMap::new, |document| document.files)
}

pub(crate) fn damaged_state(dir: &Path) -> Result<usize, StoreFailure> {
    let text = match fs::read(dir.join(STATE_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    match serde_json::from_slice::<StateDocument>(&text) {
        Ok(document) if document.version == STATE_VERSION => Ok(0),
        Ok(_) | Err(_) => Ok(1),
    }
}

pub(crate) fn write_atomic(path: &Path, content: &[u8]) -> Result<(), StoreFailure> {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or(StoreFailure)?;
    let temporary = path.with_file_name(format!(".{name}.tmp"));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(FILE_MODE)
        .open(&temporary)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(&temporary, path)?;
    Ok(())
}

fn length(path: &Path) -> Result<u64, StoreFailure> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error.into()),
    }
}

#[derive(Debug, Default)]
struct Existing {
    kept: Vec<(String, String)>,
    dropped: usize,
}

fn existing_lines(file: OutFile, path: &Path) -> Result<Existing, StoreFailure> {
    let raw = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    let mut seen = BTreeSet::new();
    let mut found = Existing::default();
    let body = raw.strip_suffix(b"\n").unwrap_or(&raw);
    let pieces: Vec<&[u8]> = if raw.is_empty() {
        Vec::new()
    } else {
        body.split(|byte| *byte == b'\n').collect()
    };
    for bytes in pieces {
        let Ok(decoded) = std::str::from_utf8(bytes) else {
            found.dropped = found.dropped.saturating_add(1);
            continue;
        };
        let line = decoded.strip_suffix('\r').unwrap_or(decoded);
        match serde_json::from_str::<Value>(line)
            .ok()
            .and_then(|value| key_of(file, &value))
        {
            Some(key) if seen.insert(key.clone()) => found.kept.push((key, line.to_owned())),
            Some(_) | None => found.dropped = found.dropped.saturating_add(1),
        }
    }
    Ok(found)
}

pub(crate) fn recorded_keys(dir: &Path, file: OutFile) -> Result<BTreeSet<String>, StoreFailure> {
    let found = existing_lines(file, &dir.join(file.file_name()))?;
    Ok(found.kept.into_iter().map(|(key, _line)| key).collect())
}

fn stale(line: &str, prune: &Prune) -> Option<()> {
    let value = serde_json::from_str::<Value>(line).ok()?;
    let account = value.get("account").and_then(Value::as_str)?;
    let processed = trade_time(&value)?;
    let held = prune
        .guards
        .iter()
        .any(|guard| match guard.overlap(&value) {
            Overlap::Overlaps => true,
            Overlap::Apart => false,
        });
    (account == prune.account && processed >= prune.from.as_str() && !held).then_some(())
}

fn joined(lines: &[String]) -> String {
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text
}

impl Store {
    pub(crate) fn open(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            files: read_state(dir),
            repaired: BTreeMap::new(),
        }
    }

    pub(crate) fn repaired(&self, file: OutFile) -> usize {
        self.repaired.get(&file).copied().unwrap_or(0)
    }

    fn read_existing(&mut self, file: OutFile) -> Result<Vec<(String, String)>, StoreFailure> {
        let found = existing_lines(file, &self.dir.join(file.file_name()))?;
        if found.dropped > 0 {
            let total = self.repaired.entry(file).or_insert(0);
            *total = total.saturating_add(found.dropped);
        }
        Ok(found.kept)
    }

    pub(crate) fn withdrawn(
        &self,
        file: OutFile,
        prunes: &[Prune],
    ) -> Result<Vec<Value>, StoreFailure> {
        let found = existing_lines(file, &self.dir.join(file.file_name()))?;
        Ok(found
            .kept
            .into_iter()
            .filter(|(key, line)| {
                prunes
                    .iter()
                    .any(|prune| !prune.keep.contains(key) && stale(line, prune).is_some())
            })
            .filter_map(|(_key, line)| serde_json::from_str::<Value>(&line).ok())
            .collect())
    }

    pub(crate) fn prune(&mut self, file: OutFile, prunes: &[Prune]) -> Result<usize, StoreFailure> {
        let before = self.repaired(file);
        let previous = self.read_existing(file)?;
        let mut removed = 0_usize;
        let mut keys = BTreeSet::new();
        let mut lines = Vec::new();
        for (key, line) in previous {
            let gone = prunes
                .iter()
                .any(|prune| !prune.keep.contains(&key) && stale(&line, prune).is_some());
            if gone {
                removed = removed.saturating_add(1);
            } else {
                keys.insert(key);
                lines.push(line);
            }
        }
        if removed > 0 || self.repaired(file) > before {
            write_atomic(&self.dir.join(file.file_name()), joined(&lines).as_bytes())?;
            self.remember(file, keys)?;
        }
        Ok(removed)
    }

    fn trusted_keys(&mut self, file: OutFile) -> Result<BTreeSet<String>, StoreFailure> {
        let path = self.dir.join(file.file_name());
        let actual = length(&path)?;
        if let Some(state) = self
            .files
            .get(file.file_name())
            .filter(|state| state.length == actual)
        {
            return Ok(state.keys.iter().cloned().collect());
        }
        let kept = self.read_existing(file)?;
        let lines: Vec<String> = kept.iter().map(|(_key, line)| line.clone()).collect();
        write_atomic(&path, joined(&lines).as_bytes())?;
        Ok(kept.into_iter().map(|(key, _line)| key).collect())
    }

    pub(crate) fn overlap(
        &mut self,
        file: OutFile,
        records: &[Value],
    ) -> Result<Overlap, StoreFailure> {
        let known = self.trusted_keys(file)?;
        Ok(records
            .iter()
            .filter_map(|record| key_of(file, record))
            .find(|key| known.contains(key))
            .map_or(Overlap::Apart, |_key| Overlap::Overlaps))
    }

    fn remember(&mut self, file: OutFile, keys: BTreeSet<String>) -> Result<(), StoreFailure> {
        let path = self.dir.join(file.file_name());
        let state = FileState {
            length: length(&path)?,
            keys: keys.into_iter().collect(),
        };
        self.files.insert(file.file_name().to_owned(), state);
        Ok(())
    }

    fn append(&mut self, file: OutFile, records: &[Value]) -> Result<Counts, StoreFailure> {
        let mut keys = self.trusted_keys(file)?;
        let mut counts = Counts::default();
        let mut fresh = Vec::new();
        for record in records {
            let Some(key) = key_of(file, record) else {
                continue;
            };
            if keys.insert(key) {
                counts.added = counts.added.saturating_add(1);
                fresh.push(record.to_string());
            } else {
                counts.present = counts.present.saturating_add(1);
            }
        }
        if !fresh.is_empty() {
            let mut handle: File = OpenOptions::new()
                .append(true)
                .create(true)
                .mode(FILE_MODE)
                .open(self.dir.join(file.file_name()))?;
            handle.write_all(joined(&fresh).as_bytes())?;
            handle.sync_all()?;
        }
        self.remember(file, keys)?;
        Ok(counts)
    }

    fn replace(
        &mut self,
        file: OutFile,
        records: &[Value],
        completeness: Completeness,
        carry: &BTreeSet<String>,
    ) -> Result<Counts, StoreFailure> {
        let path = self.dir.join(file.file_name());
        let previous = self.read_existing(file)?;
        let mut fresh: BTreeMap<String, String> = BTreeMap::new();
        let mut order = Vec::new();
        for record in records {
            let Some(key) = key_of(file, record) else {
                continue;
            };
            match fresh.entry(key.clone()) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    let _line = slot.insert(record.to_string());
                    order.push(key);
                }
                std::collections::btree_map::Entry::Occupied(_) => {}
            }
        }
        let mut counts = Counts::default();
        let mut keys = BTreeSet::new();
        let mut lines = Vec::new();
        for (key, line) in previous {
            let kept = match (fresh.remove(&key), completeness) {
                (Some(updated), _) => {
                    counts.present = counts.present.saturating_add(1);
                    Some(updated)
                }
                (None, Completeness::Partial) => Some(line),
                (None, Completeness::Whole) => carry.contains(&key).then_some(line),
            };
            if let Some(text) = kept {
                let _fresh = keys.insert(key);
                lines.push(text);
            }
        }
        for key in order {
            if let Some(text) = fresh.remove(&key) {
                counts.added = counts.added.saturating_add(1);
                let _fresh = keys.insert(key);
                lines.push(text);
            }
        }
        write_atomic(&path, joined(&lines).as_bytes())?;
        self.remember(file, keys)?;
        Ok(counts)
    }

    pub(crate) fn save(
        &mut self,
        file: OutFile,
        records: &[Value],
        completeness: Completeness,
        carry: &BTreeSet<String>,
    ) -> Result<Counts, StoreFailure> {
        match file.mode() {
            WriteMode::Append => self.append(file, records),
            WriteMode::Replace => self.replace(file, records, completeness, carry),
            WriteMode::Upsert => self.replace(file, records, Completeness::Partial, carry),
        }
    }

    pub(crate) fn commit(&self) -> Result<(), StoreFailure> {
        let document = StateDocument {
            version: STATE_VERSION,
            files: self.files.clone(),
        };
        let text = serde_json::to_string(&document).map_err(|_error| StoreFailure)?;
        write_atomic(&self.dir.join(STATE_FILE), text.as_bytes())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LabelEntry {
    seq: i64,
    number: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LabelDocument {
    version: u32,
    accounts: Vec<LabelEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LabelFailure {
    Lost,
    Storage,
}

#[derive(Debug)]
pub(crate) struct LabelBook {
    dir: PathBuf,
    numbers: BTreeMap<i64, u32>,
}

fn label_numbers(text: &str) -> Option<BTreeMap<i64, u32>> {
    let document = serde_json::from_str::<LabelDocument>(text)
        .ok()
        .filter(|document| document.version == LABEL_VERSION)?;
    let mut numbers = BTreeMap::new();
    let mut used = BTreeSet::new();
    for entry in document.accounts {
        if entry.number == 0
            || !used.insert(entry.number)
            || numbers.insert(entry.seq, entry.number).is_some()
        {
            return None;
        }
    }
    Some(numbers)
}

fn unlabelled_outputs(dir: &Path) -> Result<(), LabelFailure> {
    for file in LABELLED_FILES {
        match length(&dir.join(file.file_name())) {
            Ok(0) => {}
            Ok(_) => return Err(LabelFailure::Lost),
            Err(_) => return Err(LabelFailure::Storage),
        }
    }
    Ok(())
}

impl LabelBook {
    pub(crate) fn open(dir: &Path) -> Result<Self, LabelFailure> {
        let numbers = match fs::read_to_string(dir.join(LABEL_FILE)) {
            Ok(text) => label_numbers(&text).ok_or(LabelFailure::Lost)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                unlabelled_outputs(dir)?;
                BTreeMap::new()
            }
            Err(_) => return Err(LabelFailure::Storage),
        };
        Ok(Self {
            dir: dir.to_path_buf(),
            numbers,
        })
    }

    pub(crate) fn labels(&mut self, seqs: &[i64]) -> Result<Vec<String>, LabelFailure> {
        let mut next = self
            .numbers
            .values()
            .max()
            .copied()
            .map_or(Some(1), |last| last.checked_add(1))
            .ok_or(LabelFailure::Storage)?;
        let mut fresh: Vec<i64> = seqs
            .iter()
            .copied()
            .filter(|seq| !self.numbers.contains_key(seq))
            .collect();
        fresh.sort_unstable();
        fresh.dedup();
        if !fresh.is_empty() {
            for seq in fresh {
                let _previous = self.numbers.insert(seq, next);
                next = next.checked_add(1).ok_or(LabelFailure::Storage)?;
            }
            let document = LabelDocument {
                version: LABEL_VERSION,
                accounts: self
                    .numbers
                    .iter()
                    .map(|(seq, number)| LabelEntry {
                        seq: *seq,
                        number: *number,
                    })
                    .collect(),
            };
            let text = serde_json::to_string(&document).map_err(|_error| LabelFailure::Storage)?;
            write_atomic(&self.dir.join(LABEL_FILE), text.as_bytes())
                .map_err(|_error| LabelFailure::Storage)?;
        }
        seqs.iter()
            .map(|seq| {
                self.numbers
                    .get(seq)
                    .map(|number| format!("계좌 {number}"))
                    .ok_or(LabelFailure::Storage)
            })
            .collect()
    }
}
