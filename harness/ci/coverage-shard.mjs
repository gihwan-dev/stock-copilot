import { createHash } from "node:crypto";
import { appendFileSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { deflateRawSync, inflateRawSync } from "node:zlib";
import { LINUX_COVERAGE_JOBS } from "./split-jobs.mjs";

export const POLICY_FILE = "harness/coverage/policy.toml";
export const EXCEPTIONS_FILE = "harness/coverage/exceptions.toml";
export const SHARD_FORMAT_VERSION = 1;
export const MAX_ENCODED_LENGTH = 32768;

const SHARD_LABEL = /^([1-9]\d*)\/([1-9]\d*)$/u;
const FULL_PERCENT = 100;

export const policyDigestFromTexts = (policyText, exceptionsText) =>
  createHash("sha256")
    .update(policyText, "utf8")
    .update("\0", "utf8")
    .update(exceptionsText, "utf8")
    .digest("hex");

export const policyDigest = (root) =>
  policyDigestFromTexts(
    readFileSync(join(root, POLICY_FILE), "utf8"),
    readFileSync(join(root, EXCEPTIONS_FILE), "utf8"),
  );

export const encodeShardPayload = (shard) => {
  const encoded = deflateRawSync(Buffer.from(JSON.stringify(shard), "utf8"), {
    level: 9,
  }).toString("base64url");
  if (encoded.length > MAX_ENCODED_LENGTH) {
    throw new Error(
      `커버리지 조각 출력이 상한(${MAX_ENCODED_LENGTH})을 넘었다: ${encoded.length}`,
    );
  }
  return encoded;
};

export const decodeShardPayload = (encoded) => {
  if (typeof encoded !== "string" || encoded.length === 0) {
    throw new Error("커버리지 조각 출력이 비어 있다");
  }
  const inflated = inflateRawSync(Buffer.from(encoded, "base64url"));
  return JSON.parse(inflated.toString("utf8"));
};

export const decodeRle = (runs, expectedLength) => {
  if (!Number.isInteger(expectedLength) || expectedLength < 0) {
    throw new Error(`비트열 길이가 올바르지 않다: ${expectedLength}`);
  }
  if (!Array.isArray(runs)) {
    throw new Error("비트열 RLE가 배열이 아니다");
  }
  if (expectedLength === 0) {
    if (runs.length !== 0) {
      throw new Error("빈 비트열의 RLE가 비어 있지 않다");
    }
    return new Uint8Array(0);
  }
  if (runs.length < 2 || (runs[0] !== 0 && runs[0] !== 1)) {
    throw new Error("비트열 RLE 형식이 올바르지 않다");
  }
  const bits = new Uint8Array(expectedLength);
  let value = runs[0];
  let offset = 0;
  for (let index = 1; index < runs.length; index += 1) {
    const count = runs[index];
    if (!Number.isInteger(count) || count <= 0) {
      throw new Error(`비트열 RLE 길이가 양의 정수가 아니다: ${count}`);
    }
    if (offset + count > expectedLength) {
      throw new Error("비트열 RLE 길이가 기대보다 길다");
    }
    if (value === 1) {
      bits.fill(1, offset, offset + count);
    }
    offset += count;
    value = value === 0 ? 1 : 0;
  }
  if (offset !== expectedLength) {
    throw new Error(
      `비트열 RLE 길이가 맞지 않는다(실제 ${offset}, 기대 ${expectedLength})`,
    );
  }
  return bits;
};

const parseShardLabel = (label) => {
  const match = SHARD_LABEL.exec(typeof label === "string" ? label : "");
  if (match === null) {
    throw new Error(`커버리지 조각 이름이 올바르지 않다: ${label}`);
  }
  const index = Number.parseInt(match[1], 10);
  const total = Number.parseInt(match[2], 10);
  if (index > total) {
    throw new Error(`커버리지 조각 범위가 올바르지 않다: ${label}`);
  }
  return { index, total };
};

const mergeFileTuple = (merged, tuple) => {
  if (!Array.isArray(tuple) || tuple.length !== 9) {
    throw new Error("커버리지 파일 항목 형식이 올바르지 않다");
  }
  const [
    path,
    percent,
    totalLines,
    inLcov,
    shapeHex,
    lineCount,
    lineRle,
    regionCount,
    regionRle,
  ] = tuple;
  if (
    typeof path !== "string" ||
    path.length === 0 ||
    !Number.isInteger(percent) ||
    percent < 1 ||
    percent > FULL_PERCENT ||
    !Number.isInteger(totalLines) ||
    totalLines < 0 ||
    (inLcov !== 0 && inLcov !== 1) ||
    typeof shapeHex !== "string" ||
    shapeHex.length === 0
  ) {
    throw new Error(`커버리지 파일 항목 값이 올바르지 않다: ${String(path)}`);
  }
  const lines = decodeRle(lineRle, lineCount);
  const regions = decodeRle(regionRle, regionCount);
  const current = merged.get(path);
  if (current === undefined) {
    merged.set(path, {
      percent,
      totalLines,
      inLcov,
      shapeHex,
      lines,
      regions,
    });
    return;
  }
  if (
    current.shapeHex !== shapeHex ||
    current.percent !== percent ||
    current.totalLines !== totalLines ||
    current.lines.length !== lines.length ||
    current.regions.length !== regions.length
  ) {
    throw new Error(`${path}: 커버리지 계측 구조 해시가 조각마다 다르다`);
  }
  if (inLcov === 1) {
    current.inLcov = 1;
  }
  for (let index = 0; index < lines.length; index += 1) {
    if (lines[index] === 1) {
      current.lines[index] = 1;
    }
  }
  for (let index = 0; index < regions.length; index += 1) {
    if (regions[index] === 1) {
      current.regions[index] = 1;
    }
  }
};

const countMissed = (bits) => {
  let missed = 0;
  for (let index = 0; index < bits.length; index += 1) {
    if (bits[index] === 0) {
      missed += 1;
    }
  }
  return missed;
};

export const mergeCoverageShards = (shards, expectedPolicySha256) => {
  if (!Array.isArray(shards) || shards.length === 0) {
    return ["병합할 커버리지 조각이 없다"];
  }
  const total = shards.length;
  const seen = new Set();
  let policyFiles;
  let anyMeasured = false;
  const merged = new Map();
  try {
    for (const shard of shards) {
      if (typeof shard !== "object" || shard === null) {
        return ["커버리지 조각 형식이 올바르지 않다"];
      }
      if (shard.version !== SHARD_FORMAT_VERSION) {
        return [`커버리지 조각 버전이 다르다: ${shard.version}`];
      }
      if (shard.policy_sha256 !== expectedPolicySha256) {
        return ["커버리지 정책 해시가 현재 저장소와 일치하지 않는다"];
      }
      const spec = parseShardLabel(shard.shard);
      if (spec.total !== total) {
        return [
          `커버리지 조각 전체 수가 맞지 않는다: ${shard.shard} (기대 ${total})`,
        ];
      }
      if (seen.has(spec.index)) {
        return [`커버리지 조각이 중복됐다: ${shard.shard}`];
      }
      seen.add(spec.index);
      if (
        !Array.isArray(shard.policy_files) ||
        !shard.policy_files.every((item) => typeof item === "string")
      ) {
        return ["커버리지 대상 파일 목록 형식이 올바르지 않다"];
      }
      if (policyFiles === undefined) {
        policyFiles = shard.policy_files;
      } else if (!isDeepStrictEqual(policyFiles, shard.policy_files)) {
        return ["커버리지 대상 파일 목록이 조각마다 다르다"];
      }
      if (shard.ran_tests !== "yes" && shard.ran_tests !== "no") {
        return [`커버리지 실행 상태가 올바르지 않다: ${shard.ran_tests}`];
      }
      if (shard.ran_tests === "yes") {
        anyMeasured = true;
        if (!Array.isArray(shard.files)) {
          return ["커버리지 파일 목록이 배열이 아니다"];
        }
        for (const tuple of shard.files) {
          mergeFileTuple(merged, tuple);
        }
      }
    }
  } catch (error) {
    return [error instanceof Error ? error.message : String(error)];
  }
  const requiredFiles = policyFiles ?? [];
  if (!anyMeasured) {
    return requiredFiles.map((path) => `${path}: coverage:untested-file`);
  }
  const findings = [];
  for (const path of requiredFiles) {
    const entry = merged.get(path);
    if (entry === undefined || entry.inLcov !== 1) {
      findings.push(`${path}: coverage:unmeasured-file`);
    }
  }
  for (const [path, entry] of [...merged.entries()].sort(([left], [right]) =>
    left.localeCompare(right),
  )) {
    const missedLines = countMissed(entry.lines);
    if (entry.percent === FULL_PERCENT) {
      if (missedLines > 0) {
        findings.push(
          `${path}: coverage:uncovered-line (${missedLines} line(s) uncovered)`,
        );
      } else {
        const missedRegions = countMissed(entry.regions);
        if (missedRegions > 0) {
          findings.push(
            `${path}: coverage:uncovered-region (${missedRegions} region(s) uncovered)`,
          );
        }
      }
    } else {
      const covered = Math.max(0, entry.totalLines - missedLines);
      if (
        BigInt(covered) * BigInt(FULL_PERCENT) <
        BigInt(entry.totalLines) * BigInt(entry.percent)
      ) {
        findings.push(`${path}: coverage:below-threshold`);
      }
    }
  }
  return findings;
};

export const mergeFromNeeds = (
  root,
  needs,
  jobs = LINUX_COVERAGE_JOBS,
  digest = policyDigest(root),
) => {
  if (typeof needs !== "object" || needs === null || jobs.length === 0) {
    return { skipped: "no", problems: ["커버리지 조각 결과를 읽지 못했다"] };
  }
  for (const job of jobs) {
    const part = needs[job];
    if (part?.result !== "success") {
      return {
        skipped: "no",
        problems: [
          `${job}: 결과가 success가 아니다(${part?.result ?? "없음"})`,
        ],
      };
    }
  }
  const scopes = new Set(jobs.map((job) => needs[job]?.outputs?.heavy ?? ""));
  if (scopes.size === 1 && scopes.has("no")) {
    return { skipped: "yes", problems: [] };
  }
  const shards = [];
  for (let index = 0; index < jobs.length; index += 1) {
    const job = jobs[index];
    const part = needs[job];
    const raw = part?.outputs?.coverage;
    let decoded;
    try {
      decoded = decodeShardPayload(raw);
    } catch (error) {
      return {
        skipped: "no",
        problems: [
          `${job}: ${error instanceof Error ? error.message : String(error)}`,
        ],
      };
    }
    const expectedLabel = `${index + 1}/${jobs.length}`;
    if (decoded?.shard !== expectedLabel) {
      return {
        skipped: "no",
        problems: [
          `${job}: 조각 이름 불일치(받은 것 ${decoded?.shard ?? "없음"}, 기대 ${expectedLabel})`,
        ],
      };
    }
    shards.push(decoded);
  }
  return {
    skipped: "no",
    problems: mergeCoverageShards(shards, digest),
  };
};

const repoRoot = resolve(fileURLToPath(import.meta.url), "..", "..", "..");

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [mode, file, ...rest] = process.argv.slice(2);
  if (mode === "emit" && file !== undefined && rest.length === 0) {
    if (process.env.GITHUB_OUTPUT === undefined) {
      process.stderr.write("GITHUB_OUTPUT이 없다\n");
      process.exitCode = 1;
    } else {
      try {
        const shard = JSON.parse(readFileSync(resolve(repoRoot, file), "utf8"));
        const encoded = encodeShardPayload(shard);
        appendFileSync(process.env.GITHUB_OUTPUT, `shard=${encoded}\n`);
        process.stdout.write(
          `coverage-shard: ${shard.shard} 출력(${encoded.length}바이트)\n`,
        );
      } catch (error) {
        process.stderr.write(
          `coverage-shard: ${error instanceof Error ? error.message : String(error)}\n`,
        );
        process.exitCode = 1;
      }
    }
  } else if (mode === "merge" && file === undefined) {
    let parsed;
    try {
      parsed = JSON.parse(process.env.NEEDS ?? "");
    } catch {
      parsed = undefined;
    }
    const { skipped, problems } = mergeFromNeeds(repoRoot, parsed);
    if (skipped === "yes") {
      process.stdout.write("coverage-shard: 승인 전용 변경으로 건너뜀\n");
    } else {
      problems.forEach((problem) => process.stderr.write(`FAIL ${problem}\n`));
      process.stdout.write(`coverage-shard: ${problems.length} failure(s)\n`);
      process.exitCode = problems.length === 0 ? 0 : 1;
    }
  } else {
    process.stderr.write(
      "사용법: node harness/ci/coverage-shard.mjs emit <조각 JSON> | merge\n",
    );
    process.exitCode = 2;
  }
}
