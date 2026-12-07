use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::check_support::{Finding, read_text};
use crate::harness_workspace_tests::{
    copy_tree, fresh_directory, generate_lockfile, repository_root,
};

use super::lcov::parse_lcov;
use super::regions::Regions;
use super::shard::{
    Bit, CoverageShard, FileShard, LcovPresence, RunState, SHARD_FORMAT_VERSION, ShardSpec,
    encode_rle, measure_shard_with, policy_digest_from_texts, summarize_measurements, to_json,
    write_shard_file,
};
use super::{
    FULL_PERCENT, POLICY_FILE, Policy, Rule, check_workspace, load_exceptions, meets, parse_policy,
};

const CASES_FILE: &str = "harness/coverage/cases.toml";
const WORKSPACE_EXAMPLE: &str = "harness/coverage/workspace";
const UNTESTED_EXAMPLE: &str = "harness/coverage/untested-workspace";

const fn flip_bit(bit: Bit) -> Bit {
    match bit {
        Bit::Missed => Bit::Hit,
        Bit::Hit => Bit::Missed,
    }
}

fn decode_rle(runs: &[usize], expected_len: usize) -> Result<Vec<Bit>, String> {
    if expected_len == 0 {
        return if runs.is_empty() {
            Ok(Vec::new())
        } else {
            Err(String::from("빈 비트열의 RLE가 비어 있지 않다"))
        };
    }
    let Some((first, counts)) = runs.split_first() else {
        return Err(String::from("비트열 RLE가 비어 있다"));
    };
    if counts.is_empty() {
        return Err(String::from("비트열 RLE 길이가 부족하다"));
    }
    let mut current = match first {
        0 => Bit::Missed,
        1 => Bit::Hit,
        other => return Err(format!("비트열 시작 값이 0 또는 1이 아니다: {other}")),
    };
    let mut decoded = Vec::with_capacity(expected_len);
    let mut total: usize = 0;
    for count in counts {
        if *count == 0 {
            return Err(String::from("비트열 RLE에 0 길이가 있다"));
        }
        total = total
            .checked_add(*count)
            .ok_or_else(|| String::from("비트열 RLE 길이가 넘쳤다"))?;
        if total > expected_len {
            return Err(String::from("비트열 RLE 길이가 기대보다 길다"));
        }
        decoded.extend(std::iter::repeat_n(current, *count));
        current = flip_bit(current);
    }
    if total != expected_len {
        return Err(format!(
            "비트열 RLE 길이가 맞지 않는다(실제 {total}, 기대 {expected_len})"
        ));
    }
    Ok(decoded)
}

#[derive(Debug, Clone)]
struct MergedFile {
    percent: u32,
    total_lines: usize,
    in_lcov: LcovPresence,
    shape_hex: String,
    lines: Vec<Bit>,
    regions: Vec<Bit>,
}

fn or_bits(target: &mut [Bit], incoming: &[Bit]) {
    for (slot, bit) in target.iter_mut().zip(incoming.iter()) {
        if *bit == Bit::Hit {
            *slot = Bit::Hit;
        }
    }
}

fn merge_file_entry(
    merged: &mut BTreeMap<String, MergedFile>,
    entry: &FileShard,
) -> Result<(), String> {
    let line_bits = decode_rle(&entry.line_rle, entry.line_count)?;
    let region_bits = decode_rle(&entry.region_rle, entry.region_count)?;
    let Some(current) = merged.get_mut(&entry.path) else {
        merged.insert(
            entry.path.clone(),
            MergedFile {
                percent: entry.percent,
                total_lines: entry.total_lines,
                in_lcov: entry.in_lcov,
                shape_hex: entry.shape_hex.clone(),
                lines: line_bits,
                regions: region_bits,
            },
        );
        return Ok(());
    };
    let same_shape = current.shape_hex == entry.shape_hex
        && current.percent == entry.percent
        && current.total_lines == entry.total_lines
        && current.lines.len() == line_bits.len()
        && current.regions.len() == region_bits.len();
    if !same_shape {
        return Err(format!(
            "{}: 커버리지 계측 구조 해시가 조각마다 다르다",
            entry.path
        ));
    }
    if entry.in_lcov == LcovPresence::Present {
        current.in_lcov = LcovPresence::Present;
    }
    or_bits(&mut current.lines, &line_bits);
    or_bits(&mut current.regions, &region_bits);
    Ok(())
}

fn evaluate_merged(
    policy_list: &[String],
    merged: &BTreeMap<String, MergedFile>,
) -> BTreeSet<Finding<Rule>> {
    let mut findings = BTreeSet::new();
    for path in policy_list {
        let measured = merged
            .get(path)
            .is_some_and(|entry| entry.in_lcov == LcovPresence::Present);
        if !measured {
            findings.insert(Finding::whole_file(path, Rule::UnmeasuredFile));
        }
    }
    for (path, entry) in merged {
        let missed_lines = entry
            .lines
            .iter()
            .filter(|bit| **bit == Bit::Missed)
            .count();
        if entry.percent == FULL_PERCENT {
            if missed_lines > 0 {
                findings.insert(Finding::whole_file(path, Rule::UncoveredLine));
            } else if entry.regions.contains(&Bit::Missed) {
                findings.insert(Finding::whole_file(path, Rule::UncoveredRegion));
            }
        } else {
            let covered = entry.total_lines.saturating_sub(missed_lines);
            if !meets(covered, entry.total_lines, entry.percent) {
                findings.insert(Finding::whole_file(path, Rule::BelowThreshold));
            }
        }
    }
    findings
}

fn merge_shards(
    shards: &[CoverageShard],
    expected_policy_sha256: &str,
) -> Result<BTreeSet<Finding<Rule>>, String> {
    if shards.is_empty() {
        return Err(String::from("병합할 커버리지 조각이 없다"));
    }
    let total = shards.len();
    let mut seen_indices = BTreeSet::new();
    let mut required_files: Option<&[String]> = None;
    let mut any_measured = false;
    let mut merged: BTreeMap<String, MergedFile> = BTreeMap::new();
    for shard in shards {
        if shard.version != SHARD_FORMAT_VERSION {
            return Err(format!("커버리지 조각 버전이 다르다: {}", shard.version));
        }
        if shard.policy_sha256 != expected_policy_sha256 {
            return Err(String::from("커버리지 정책 해시가 일치하지 않는다"));
        }
        let spec = ShardSpec::parse(&shard.shard)?;
        if spec.total != total {
            return Err(format!(
                "커버리지 조각 전체 수가 맞지 않는다: {} (기대 {total})",
                shard.shard
            ));
        }
        if !seen_indices.insert(spec.index) {
            return Err(format!("커버리지 조각이 중복됐다: {}", shard.shard));
        }
        match required_files {
            None => required_files = Some(&shard.policy_files),
            Some(existing) if existing != shard.policy_files.as_slice() => {
                return Err(String::from("커버리지 대상 파일 목록이 조각마다 다르다"));
            }
            Some(_) => {}
        }
        if shard.run_state == RunState::Measured {
            any_measured = true;
            for entry in &shard.files {
                merge_file_entry(&mut merged, entry)?;
            }
        }
    }
    let policy_list = required_files.unwrap_or(&[]);
    if !any_measured {
        return Ok(policy_list
            .iter()
            .map(|path| Finding::whole_file(path, Rule::UntestedFile))
            .collect());
    }
    Ok(evaluate_merged(policy_list, &merged))
}

fn root_policy(root: &Path) -> Policy {
    parse_policy(&read_text(&root.join(POLICY_FILE)).expect("read policy")).expect("parse policy")
}

fn file_rules(findings: &BTreeSet<Finding<Rule>>) -> BTreeSet<(String, Rule)> {
    findings
        .iter()
        .map(|finding| (finding.path.clone(), finding.rule))
        .collect()
}

fn prepare_workspace_example(root: &Path, prefix: &str) -> (PathBuf, Vec<super::Exception>) {
    let table: toml::Table = read_text(&root.join(CASES_FILE))
        .expect("read coverage cases")
        .parse()
        .expect("parse coverage cases");
    let workspace_case = table.get("workspace").expect("workspace case");
    let directory = fresh_directory(root, prefix);
    copy_tree(&root.join(WORKSPACE_EXAMPLE), &directory);
    generate_lockfile(&directory.join("Cargo.toml"));
    let exceptions_file = workspace_case
        .get("exceptions")
        .and_then(toml::Value::as_str)
        .expect("exceptions file");
    fs::copy(
        root.join(exceptions_file),
        directory.join("coverage-exceptions.toml"),
    )
    .expect("copy exceptions");
    let exceptions =
        load_exceptions(&directory, "coverage-exceptions.toml").expect("load exceptions");
    (directory, exceptions)
}

#[test]
fn shard_spec_parses_valid_ranges_and_rejects_malformed_values() {
    assert_eq!(
        ShardSpec::parse("1/3").expect("1/3"),
        ShardSpec { index: 1, total: 3 }
    );
    assert_eq!(
        ShardSpec::parse("3/3").expect("3/3").partition_arg(),
        "hash:3/3"
    );
    for bad in ["", "0/3", "4/3", "1/0", "01/3", "1/03", "1", "a/3", "1/b"] {
        assert!(!ShardSpec::parse(bad).expect_err(bad).is_empty(), "{bad}");
    }
}

#[test]
fn rle_round_trips_empty_uniform_and_alternating_bitsets() {
    let cases = [
        Vec::new(),
        vec![Bit::Hit, Bit::Hit, Bit::Hit],
        vec![Bit::Missed, Bit::Missed],
        vec![
            Bit::Hit,
            Bit::Missed,
            Bit::Missed,
            Bit::Hit,
            Bit::Hit,
            Bit::Missed,
        ],
    ];
    for bits in cases {
        let encoded = encode_rle(&bits);
        let decoded = decode_rle(&encoded, bits.len()).expect("decode rle");
        assert_eq!(decoded, bits);
    }
    assert!(
        !decode_rle(&[1, 2], 0)
            .expect_err("non-empty zero")
            .is_empty(),
        "non-empty zero"
    );
    assert!(
        !decode_rle(&[], 1).expect_err("empty non-zero").is_empty(),
        "empty non-zero"
    );
    assert!(
        !decode_rle(&[2, 1], 1)
            .expect_err("bad start bit")
            .is_empty(),
        "bad start bit"
    );
    assert!(
        !decode_rle(&[1, 0], 1).expect_err("zero run").is_empty(),
        "zero run"
    );
    assert!(
        !decode_rle(&[1, 2], 3).expect_err("short total").is_empty(),
        "short total"
    );
    assert!(
        !decode_rle(&[1, 4], 3).expect_err("long total").is_empty(),
        "long total"
    );
}

#[test]
fn check_workspace_measures_without_building_uninstrumented_target_debug() {
    let root = repository_root();
    let (directory, exceptions) = prepare_workspace_example(&root, "coverage-no-duplicate-build");
    let findings =
        check_workspace(&directory, &root_policy(&root), &exceptions).expect("check workspace");
    assert!(!findings.is_empty());
    assert!(
        !directory.join("target/debug").exists(),
        "uninstrumented target/debug build must not run when tests exist"
    );
}

#[test]
fn partitioned_shards_match_single_run_verdict_on_workspace_fixture() {
    let root = repository_root();
    let (directory, exceptions) = prepare_workspace_example(&root, "coverage-sharded-workspace");
    let policy = root_policy(&root);
    let single = check_workspace(&directory, &policy, &exceptions).expect("single run");
    let digest = policy_digest_from_texts("policy", "exceptions");
    let shards: Vec<CoverageShard> = ["1/3", "2/3", "3/3"]
        .into_iter()
        .map(|spec| {
            measure_shard_with(
                &directory,
                &policy,
                &exceptions,
                ShardSpec::parse(spec).expect("spec"),
                digest.clone(),
            )
            .expect("shard measurement")
        })
        .collect();
    let merged = merge_shards(&shards, &digest).expect("merge shards");
    assert_eq!(file_rules(&merged), file_rules(&single));
    let output_path = directory.join("target/coverage/shard-1.json");
    let first = shards.first().expect("first shard");
    write_shard_file(&output_path, first).expect("write shard");
    let parsed: serde_json::Value =
        serde_json::from_str(&read_text(&output_path).expect("read shard")).expect("parse json");
    assert_eq!(parsed, to_json(first));
}

#[test]
fn partitioned_shards_report_untested_files_on_empty_workspace_fixture() {
    let root = repository_root();
    let policy = root_policy(&root);
    let digest = policy_digest_from_texts("policy", "exceptions");
    let untested_dir = fresh_directory(&root, "coverage-sharded-untested");
    copy_tree(&root.join(UNTESTED_EXAMPLE), &untested_dir);
    generate_lockfile(&untested_dir.join("Cargo.toml"));
    let empty_shards: Vec<CoverageShard> = ["1/2", "2/2"]
        .into_iter()
        .map(|spec| {
            measure_shard_with(
                &untested_dir,
                &policy,
                &[],
                ShardSpec::parse(spec).expect("spec"),
                digest.clone(),
            )
            .expect("empty shard")
        })
        .collect();
    assert!(
        empty_shards
            .iter()
            .all(|item| item.run_state == RunState::Empty)
    );
    let merged_empty = merge_shards(&empty_shards, &digest).expect("merge empty");
    let single_empty = check_workspace(&untested_dir, &policy, &[]).expect("single empty");
    assert_eq!(merged_empty, single_empty);
}

#[derive(Clone, Copy)]
enum HitSide {
    First,
    Second,
}

fn sample_shard(
    root: &Path,
    policy: &Policy,
    label: &str,
    digest: &str,
    side: HitSide,
) -> CoverageShard {
    let path = "crates/domain/src/sample.rs";
    let (first_hit, second_hit) = match side {
        HitSide::First => (true, false),
        HitSide::Second => (false, true),
    };
    let lcov = match side {
        HitSide::First => format!("SF:{path}\nDA:1,1\nDA:2,0\nend_of_record\n"),
        HitSide::Second => format!("SF:{path}\nDA:1,0\nDA:2,1\nend_of_record\n"),
    };
    let counts = parse_lcov(&lcov, root);
    let regions: Regions = BTreeMap::from([(
        String::from(path),
        BTreeMap::from([((1, 1, 1, 5), first_hit), ((2, 1, 2, 5), second_hit)]),
    )]);
    let files = summarize_measurements(root, policy, &BTreeMap::new(), &counts, &regions)
        .expect("summarize");
    CoverageShard {
        version: 1,
        shard: String::from(label),
        policy_sha256: String::from(digest),
        run_state: RunState::Measured,
        policy_files: vec![String::from(path)],
        files,
    }
}

#[test]
fn merge_shards_combines_complementary_hits_and_rejects_mismatched_policy_or_shape() {
    let root = repository_root();
    let policy = root_policy(&root);
    let digest = policy_digest_from_texts("p", "e");
    let shard_a = sample_shard(&root, &policy, "1/2", &digest, HitSide::First);
    let shard_b = sample_shard(&root, &policy, "2/2", &digest, HitSide::Second);
    assert_eq!(
        merge_shards(&[shard_a.clone(), shard_b.clone()], &digest).expect("merged clean"),
        BTreeSet::new()
    );
    assert!(
        !merge_shards(&[shard_a.clone(), shard_b.clone()], "other")
            .expect_err("policy digest mismatch")
            .is_empty(),
        "policy digest mismatch"
    );
    assert!(
        !merge_shards(&[shard_a.clone(), shard_a.clone()], &digest)
            .expect_err("duplicate shard")
            .is_empty(),
        "duplicate shard"
    );
    let mut tampered = shard_b;
    if let Some(first) = tampered.files.first_mut() {
        first.shape_hex = String::from("0000000000000000");
        first.in_lcov = LcovPresence::Present;
    }
    assert!(
        !merge_shards(&[shard_a, tampered], &digest)
            .expect_err("shape digest mismatch")
            .is_empty(),
        "shape digest mismatch"
    );
}
