use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::check_support::read_text;
use crate::workspace_sources::relative_text;

use super::lcov::{LineCounts, parse_lcov};
use super::regions::{RegionKey, Regions, parse_regions};
use super::source_role::{SourceRole, source_role};
use super::{
    EXCEPTIONS_FILE, Exception, FULL_PERCENT, Measurement, POLICY_FILE, Policy, excepted_lines,
    load_exceptions, measure_partition, parse_policy, policy_files, threshold_for,
};

pub(crate) const SHARD_FORMAT_VERSION: u32 = 1;
const SHAPE_DIGEST_BYTES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShardSpec {
    pub(crate) index: usize,
    pub(crate) total: usize,
}

impl ShardSpec {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let Some((left, right)) = raw.split_once('/') else {
            return Err(format!("커버리지 조각 형식이 틀렸다({raw}): <번호>/<전체>"));
        };
        if left.starts_with('0') || right.starts_with('0') {
            return Err(format!("커버리지 조각 형식이 틀렸다({raw}): 1 이상의 정수"));
        }
        let index: usize = left
            .parse()
            .map_err(|error| format!("커버리지 조각 번호가 숫자가 아니다({raw}): {error}"))?;
        let total: usize = right
            .parse()
            .map_err(|error| format!("커버리지 전체 조각 수가 숫자가 아니다({raw}): {error}"))?;
        if index == 0 || total == 0 || index > total {
            return Err(format!("커버리지 조각 범위가 틀렸다({raw}): 1..={total}"));
        }
        Ok(Self { index, total })
    }

    pub(crate) fn label(self) -> String {
        format!("{}/{}", self.index, self.total)
    }

    pub(crate) fn partition_arg(self) -> String {
        format!("hash:{}/{}", self.index, self.total)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bit {
    Missed,
    Hit,
}

impl Bit {
    const fn from_count(count: u64) -> Self {
        if count == 0 { Self::Missed } else { Self::Hit }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunState {
    Empty,
    Measured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LcovPresence {
    Absent,
    Present,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileShard {
    pub(crate) path: String,
    pub(crate) percent: u32,
    pub(crate) total_lines: usize,
    pub(crate) in_lcov: LcovPresence,
    pub(crate) shape_hex: String,
    pub(crate) line_count: usize,
    pub(crate) line_rle: Vec<usize>,
    pub(crate) region_count: usize,
    pub(crate) region_rle: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CoverageShard {
    pub(crate) version: u32,
    pub(crate) shard: String,
    pub(crate) policy_sha256: String,
    pub(crate) run_state: RunState,
    pub(crate) policy_files: Vec<String>,
    pub(crate) files: Vec<FileShard>,
}

pub(crate) fn encode_rle(bits: &[Bit]) -> Vec<usize> {
    let Some((first, rest)) = bits.split_first() else {
        return Vec::new();
    };
    let mut encoded = Vec::new();
    encoded.push(match first {
        Bit::Missed => 0,
        Bit::Hit => 1,
    });
    let mut current = *first;
    let mut run_len: usize = 1;
    for bit in rest {
        if *bit == current {
            run_len = run_len.saturating_add(1);
        } else {
            encoded.push(run_len);
            current = *bit;
            run_len = 1;
        }
    }
    encoded.push(run_len);
    encoded
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        let _written = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn policy_digest_from_texts(policy_text: &str, exceptions_text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(policy_text.as_bytes());
    hasher.update(b"\0");
    hasher.update(exceptions_text.as_bytes());
    let digest = hasher.finalize();
    hex_lower(&digest)
}

pub(crate) fn policy_digest(workspace: &Path) -> Result<String, String> {
    let policy_text = read_text(&workspace.join(POLICY_FILE))?;
    let exceptions_text = read_text(&workspace.join(EXCEPTIONS_FILE))?;
    Ok(policy_digest_from_texts(&policy_text, &exceptions_text))
}

fn hash_usize(hasher: &mut Sha256, value: usize) {
    hasher.update(value.to_string().as_bytes());
    hasher.update(b",");
}

fn file_shape_hex(
    path: &str,
    percent: u32,
    total_lines: usize,
    lines: &[usize],
    regions: &[RegionKey],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.as_bytes());
    hasher.update(b"\0");
    hasher.update(percent.to_le_bytes());
    hash_usize(&mut hasher, total_lines);
    hash_usize(&mut hasher, lines.len());
    for line in lines {
        hash_usize(&mut hasher, *line);
    }
    hash_usize(&mut hasher, regions.len());
    for (start_line, start_col, end_line, end_col) in regions {
        hash_usize(&mut hasher, *start_line);
        hash_usize(&mut hasher, *start_col);
        hash_usize(&mut hasher, *end_line);
        hash_usize(&mut hasher, *end_col);
    }
    let digest = hasher.finalize();
    let prefix = digest.get(..SHAPE_DIGEST_BYTES).unwrap_or(&digest);
    hex_lower(prefix)
}

fn collect_line_bits(line_map: &LineCounts, allowed: &BTreeSet<usize>) -> (Vec<usize>, Vec<Bit>) {
    let mut tracked = Vec::new();
    let mut bits = Vec::new();
    for (line, count) in line_map {
        if !allowed.contains(line) {
            tracked.push(*line);
            bits.push(Bit::from_count(*count));
        }
    }
    (tracked, bits)
}

fn collect_region_bits(
    percent: u32,
    file_regions: Option<&BTreeMap<RegionKey, bool>>,
    allowed: &BTreeSet<usize>,
) -> (Vec<RegionKey>, Vec<Bit>) {
    if percent != FULL_PERCENT {
        return (Vec::new(), Vec::new());
    }
    let Some(entries) = file_regions else {
        return (Vec::new(), Vec::new());
    };
    let mut tracked = Vec::new();
    let mut bits = Vec::new();
    for (key, executed) in entries {
        let (start_line, _, _, _) = *key;
        if !allowed.contains(&start_line) {
            tracked.push(*key);
            bits.push(Bit::from_count(u64::from(*executed)));
        }
    }
    (tracked, bits)
}

fn build_file_shard(
    path: String,
    percent: u32,
    counts: &BTreeMap<String, LineCounts>,
    regions: &Regions,
    allowed: &BTreeSet<usize>,
) -> FileShard {
    let empty_lines = LineCounts::new();
    let in_lcov = if counts.contains_key(&path) {
        LcovPresence::Present
    } else {
        LcovPresence::Absent
    };
    let line_map = counts.get(&path).unwrap_or(&empty_lines);
    let total_lines = line_map.len();
    let (tracked_lines, line_bits) = collect_line_bits(line_map, allowed);
    let (tracked_regions, region_bits) = collect_region_bits(percent, regions.get(&path), allowed);
    let shape_hex = file_shape_hex(
        &path,
        percent,
        total_lines,
        &tracked_lines,
        &tracked_regions,
    );
    let line_count = line_bits.len();
    let region_count = region_bits.len();
    FileShard {
        path,
        percent,
        total_lines,
        in_lcov,
        shape_hex,
        line_count,
        line_rle: encode_rle(&line_bits),
        region_count,
        region_rle: encode_rle(&region_bits),
    }
}

pub(crate) fn summarize_measurements(
    workspace: &Path,
    policy: &Policy,
    excepted: &BTreeMap<String, BTreeSet<usize>>,
    counts: &BTreeMap<String, LineCounts>,
    regions: &Regions,
) -> Result<Vec<FileShard>, String> {
    let empty_allowed = BTreeSet::new();
    let mut candidate_paths: BTreeSet<String> = counts.keys().cloned().collect();
    for path in regions.keys() {
        if !candidate_paths.contains(path)
            && source_role(workspace, &workspace.join(path))? == SourceRole::Product
        {
            candidate_paths.insert(path.clone());
        }
    }
    let mut entries = Vec::new();
    for path in candidate_paths {
        let Some(percent) = threshold_for(policy, &path) else {
            continue;
        };
        let allowed = excepted.get(&path).unwrap_or(&empty_allowed);
        entries.push(build_file_shard(path, percent, counts, regions, allowed));
    }
    Ok(entries)
}

pub(crate) fn measure_shard_with(
    workspace: &Path,
    policy: &Policy,
    exceptions: &[Exception],
    spec: ShardSpec,
    policy_sha256: String,
) -> Result<CoverageShard, String> {
    let excepted = excepted_lines(workspace, exceptions)?;
    let required_files: Vec<String> = policy_files(workspace, policy)?
        .iter()
        .map(|path| relative_text(workspace, path))
        .collect();
    let partition = spec.partition_arg();
    match measure_partition(workspace, &policy.packages, Some(&partition))? {
        Measurement::Empty => Ok(CoverageShard {
            version: SHARD_FORMAT_VERSION,
            shard: spec.label(),
            policy_sha256,
            run_state: RunState::Empty,
            policy_files: required_files,
            files: Vec::new(),
        }),
        Measurement::Measured {
            lcov: line_report,
            regions: region_report,
        } => {
            let counts = parse_lcov(&line_report, workspace);
            let regions = parse_regions(&region_report, workspace)
                .ok_or_else(|| String::from("cargo llvm-cov JSON 보고서를 읽지 못했다"))?;
            let files = summarize_measurements(workspace, policy, &excepted, &counts, &regions)?;
            Ok(CoverageShard {
                version: SHARD_FORMAT_VERSION,
                shard: spec.label(),
                policy_sha256,
                run_state: RunState::Measured,
                policy_files: required_files,
                files,
            })
        }
    }
}

pub(crate) fn to_json(shard: &CoverageShard) -> Value {
    let files: Vec<Value> = shard
        .files
        .iter()
        .map(|entry| {
            let presence: u8 = match entry.in_lcov {
                LcovPresence::Absent => 0,
                LcovPresence::Present => 1,
            };
            json!([
                entry.path,
                entry.percent,
                entry.total_lines,
                presence,
                entry.shape_hex,
                entry.line_count,
                entry.line_rle,
                entry.region_count,
                entry.region_rle,
            ])
        })
        .collect();
    let ran_tests = match shard.run_state {
        RunState::Empty => "no",
        RunState::Measured => "yes",
    };
    json!({
        "version": shard.version,
        "shard": shard.shard,
        "policy_sha256": shard.policy_sha256,
        "ran_tests": ran_tests,
        "policy_files": shard.policy_files,
        "files": files,
    })
}

pub(crate) fn write_shard_file(path: &Path, shard: &CoverageShard) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    let serialized = serde_json::to_string(&to_json(shard))
        .map_err(|error| format!("커버리지 조각 JSON 직렬화 실패: {error}"))?;
    fs::write(path, serialized).map_err(|error| format!("{}: {error}", path.display()))
}

pub(crate) fn run_shard(workspace: &Path, raw_spec: &str, output: &Path) -> Result<(), String> {
    let spec = ShardSpec::parse(raw_spec)?;
    let policy = parse_policy(&read_text(&workspace.join(POLICY_FILE))?)?;
    let exceptions = load_exceptions(workspace, EXCEPTIONS_FILE)?;
    let digest = policy_digest(workspace)?;
    let shard = measure_shard_with(workspace, &policy, &exceptions, spec, digest)?;
    let destination = if output.is_absolute() {
        output.to_path_buf()
    } else {
        workspace.join(output)
    };
    write_shard_file(&destination, &shard)
}
