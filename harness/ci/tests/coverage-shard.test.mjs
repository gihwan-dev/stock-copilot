import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import {
  MAX_ENCODED_LENGTH,
  SHARD_FORMAT_VERSION,
  decodeRle,
  decodeShardPayload,
  encodeShardPayload,
  mergeCoverageShards,
  mergeFromNeeds,
  policyDigest,
  policyDigestFromTexts,
} from "../coverage-shard.mjs";
import {
  APP_LINUX_SHARDS,
  HOOKS_LINUX_PARTS,
  LINUX_COVERAGE_JOBS,
  LINUX_COVERAGE_PARTS,
  LINUX_PARTS,
  PR_PARTS,
} from "../split-jobs.mjs";
import { repoRoot, scratch } from "./signature-repo.mjs";

const sampleDigest = policyDigest(repoRoot);

const makeShard = (overrides = {}) => ({
  version: SHARD_FORMAT_VERSION,
  shard: "1/2",
  policy_sha256: sampleDigest,
  ran_tests: "yes",
  policy_files: ["crates/domain/src/a.rs"],
  files: [
    [
      "crates/domain/src/a.rs",
      100,
      4,
      1,
      "abcd1234ef567890",
      4,
      [1, 4],
      4,
      [1, 4],
    ],
  ],
  ...overrides,
});

test("coverage-shard RLE 디코딩은 빈 열·균일·교차 비트열을 복원하고 잘못된 형식을 거부한다", () => {
  assert.deepEqual([...decodeRle([], 0)], []);
  assert.deepEqual([...decodeRle([1, 3], 3)], [1, 1, 1]);
  assert.deepEqual([...decodeRle([0, 2, 1, 2], 5)], [0, 0, 1, 0, 0]);
  for (const [runs, len] of [
    [[1, 1], 0],
    [[], 1],
    [[2, 1], 1],
    [[1, 0], 1],
    [[1, 2], 3],
    [[1, 4], 3],
  ]) {
    assert.throws(() => decodeRle(runs, len), `${JSON.stringify(runs)} ${len}`);
  }
});

test("coverage-shard 병합은 상보적 조각을 합쳐 통과시키고 누락·미계측·임계값 미달·변조를 거부한다", () => {
  const part1 = makeShard({
    shard: "1/2",
    files: [
      [
        "crates/domain/src/a.rs",
        100,
        4,
        1,
        "abcd1234ef567890",
        4,
        [1, 2, 2],
        4,
        [1, 2, 2],
      ],
    ],
  });
  const part2 = makeShard({
    shard: "2/2",
    files: [
      [
        "crates/domain/src/a.rs",
        100,
        4,
        1,
        "abcd1234ef567890",
        4,
        [0, 2, 2],
        4,
        [0, 2, 2],
      ],
    ],
  });
  assert.deepEqual(mergeCoverageShards([part1, part2], sampleDigest), []);

  const missedLine = makeShard({
    shard: "2/2",
    files: [
      [
        "crates/domain/src/a.rs",
        100,
        4,
        1,
        "abcd1234ef567890",
        4,
        [0, 3, 1],
        4,
        [0, 2, 2],
      ],
    ],
  });
  assert.deepEqual(mergeCoverageShards([part1, missedLine], sampleDigest), [
    "crates/domain/src/a.rs: coverage:uncovered-line (1 line(s) uncovered)",
  ]);

  const missedRegion = makeShard({
    shard: "2/2",
    files: [
      [
        "crates/domain/src/a.rs",
        100,
        4,
        1,
        "abcd1234ef567890",
        4,
        [0, 2, 2],
        4,
        [0, 3, 1],
      ],
    ],
  });
  assert.deepEqual(mergeCoverageShards([part1, missedRegion], sampleDigest), [
    "crates/domain/src/a.rs: coverage:uncovered-region (1 region(s) uncovered)",
  ]);

  const unmeasured = makeShard({
    shard: "1/1",
    policy_files: ["crates/domain/src/a.rs", "crates/domain/src/orphan.rs"],
  });
  assert.deepEqual(mergeCoverageShards([unmeasured], sampleDigest), [
    "crates/domain/src/orphan.rs: coverage:unmeasured-file",
  ]);

  const untested = makeShard({
    shard: "1/1",
    ran_tests: "no",
    files: [],
  });
  assert.deepEqual(mergeCoverageShards([untested], sampleDigest), [
    "crates/domain/src/a.rs: coverage:untested-file",
  ]);

  const relaxedOk = makeShard({
    shard: "1/1",
    files: [
      [
        "crates/domain/src/a.rs",
        95,
        20,
        1,
        "abcd1234ef567890",
        20,
        [1, 19, 1],
        0,
        [],
      ],
    ],
  });
  assert.deepEqual(mergeCoverageShards([relaxedOk], sampleDigest), []);

  const relaxedFail = makeShard({
    shard: "1/1",
    files: [
      [
        "crates/domain/src/a.rs",
        95,
        20,
        1,
        "abcd1234ef567890",
        20,
        [1, 18, 2],
        0,
        [],
      ],
    ],
  });
  assert.deepEqual(mergeCoverageShards([relaxedFail], sampleDigest), [
    "crates/domain/src/a.rs: coverage:below-threshold",
  ]);

  assert.equal(
    mergeCoverageShards(
      [part1, part2],
      policyDigestFromTexts("other", "exceptions"),
    ).length,
    1,
  );
  assert.equal(mergeCoverageShards([part1, part1], sampleDigest).length, 1);
  const wrongShape = makeShard({
    shard: "2/2",
    files: [
      [
        "crates/domain/src/a.rs",
        100,
        4,
        1,
        "0000000000000000",
        4,
        [0, 2, 2],
        4,
        [0, 2, 2],
      ],
    ],
  });
  assert.equal(
    mergeCoverageShards([part1, wrongShape], sampleDigest).length,
    1,
  );
});

test("coverage-shard 압축·CLI는 250개 파일 규모의 조각도 상한 안에서 왕복하고 승인 전용 건너뛰기를 처리한다", () => {
  const bigFiles = Array.from({ length: 260 }, (_, index) => [
    `crates/domain/src/module_${index}.rs`,
    100,
    150,
    1,
    `${String(index).padStart(16, "0")}`,
    150,
    [1, 40, 20, 40, 20, 30],
    220,
    [1, 60, 30, 60, 30, 40],
  ]);
  const bigShard = makeShard({
    shard: "1/3",
    policy_files: bigFiles.map((entry) => entry[0]),
    files: bigFiles,
  });
  const encoded = encodeShardPayload(bigShard);
  assert.ok(encoded.length < MAX_ENCODED_LENGTH, String(encoded.length));
  assert.deepEqual(decodeShardPayload(encoded), bigShard);

  const skippedNeeds = Object.fromEntries(
    LINUX_COVERAGE_JOBS.map((job) => [
      job,
      { result: "success", outputs: { heavy: "no", checked: "yes" } },
    ]),
  );
  assert.deepEqual(mergeFromNeeds(repoRoot, skippedNeeds), {
    skipped: "yes",
    problems: [],
  });
  const failedSkippedNeeds = {
    ...skippedNeeds,
    [LINUX_COVERAGE_JOBS[0]]: {
      result: "failure",
      outputs: { heavy: "no", checked: "yes" },
    },
  };
  const failedSkipped = mergeFromNeeds(repoRoot, failedSkippedNeeds);
  assert.equal(failedSkipped.skipped, "no");
  assert.equal(failedSkipped.problems.length, 1);

  const dir = scratch("coverage-shard-cli-");
  const shardPath = join(dir, "shard.json");
  const outPath = join(dir, "github-output");
  const script = join(repoRoot, "harness/ci/coverage-shard.mjs");
  const fullShards = LINUX_COVERAGE_JOBS.map((_, index) =>
    makeShard({ shard: `${index + 1}/${LINUX_COVERAGE_JOBS.length}` }),
  );
  writeFileSync(shardPath, JSON.stringify(fullShards[0]));
  const emitted = spawnSync(process.execPath, [script, "emit", shardPath], {
    encoding: "utf8",
    env: { PATH: process.env.PATH, GITHUB_OUTPUT: outPath },
  });
  assert.equal(emitted.status, 0, emitted.stderr);
  const line = readFileSync(outPath, "utf8").trim();
  assert.ok(line.startsWith("shard="));
  const needs = Object.fromEntries(
    LINUX_COVERAGE_JOBS.map((job, index) => [
      job,
      {
        result: "success",
        outputs: {
          heavy: "",
          checked: "yes",
          coverage: encodeShardPayload(fullShards[index]),
        },
      },
    ]),
  );
  const merged = spawnSync(process.execPath, [script, "merge"], {
    encoding: "utf8",
    env: { PATH: process.env.PATH, NEEDS: JSON.stringify(needs) },
  });
  assert.equal(merged.status, 0, merged.stderr);
});

test("coverage-shard 4분할 병합은 모든 정책 크레이트 합집합을 보존하고 샤드 누락·중복·불일치를 거부한다", () => {
  assert.equal(LINUX_COVERAGE_PARTS, 4);
  assert.equal(LINUX_COVERAGE_JOBS.length, 4);
  assert.equal(APP_LINUX_SHARDS, 2);
  assert.equal(HOOKS_LINUX_PARTS, 1);
  assert.equal(LINUX_PARTS.length + Object.keys(PR_PARTS).length, 18);
  const policyText = readFileSync(
    join(repoRoot, "harness/coverage/policy.toml"),
    "utf8",
  );
  const policyPackages = [
    ...(policyText
      .match(/^packages\s*=\s*\[([^\]]+)\]/mu)?.[1]
      .matchAll(/"([^"]+)"/gu) ?? []),
  ].map((match) => match[1]);
  assert.deepEqual(policyPackages, [
    "domain",
    "order-execution",
    "application",
    "testkit-ports",
  ]);
  const policyFiles = policyPackages.map(
    (name, index) => `crates/${name}/src/f${index}.rs`,
  );
  const shardFile = (file, index, coveredShard) => [
    file,
    100,
    4,
    1,
    `deadbeef0000000${index}`,
    4,
    coveredShard === index ? [1, 4] : [0, 4],
    4,
    coveredShard === index ? [1, 4] : [0, 4],
  ];
  const fourShards = Array.from({ length: 4 }, (_, index) =>
    makeShard({
      shard: `${index + 1}/4`,
      policy_files: policyFiles,
      files: policyFiles.map((file, fileIndex) =>
        shardFile(file, fileIndex, index),
      ),
    }),
  );
  assert.deepEqual(mergeCoverageShards(fourShards, sampleDigest), []);

  const fourNeeds = Object.fromEntries(
    LINUX_COVERAGE_JOBS.map((job, index) => [
      job,
      {
        result: "success",
        outputs: {
          heavy: "",
          checked: "yes",
          coverage: encodeShardPayload(fourShards[index]),
        },
      },
    ]),
  );
  assert.deepEqual(mergeFromNeeds(repoRoot, fourNeeds), {
    skipped: "no",
    problems: [],
  });

  const missingFourth = { ...fourNeeds };
  delete missingFourth[LINUX_COVERAGE_JOBS[3]];
  assert.equal(mergeFromNeeds(repoRoot, missingFourth).problems.length, 1);

  const duplicateFirst = {
    ...fourNeeds,
    [LINUX_COVERAGE_JOBS[3]]: fourNeeds[LINUX_COVERAGE_JOBS[0]],
  };
  assert.equal(mergeFromNeeds(repoRoot, duplicateFirst).problems.length, 1);

  const wrongTotal = makeShard({
    ...fourShards[3],
    shard: "3/3",
  });
  assert.equal(
    mergeCoverageShards([...fourShards.slice(0, 3), wrongTotal], sampleDigest)
      .length,
    1,
  );

  const uncoveredFourth = makeShard({
    ...fourShards[3],
    files: policyFiles.map((file, fileIndex) =>
      fileIndex === 3
        ? [file, 100, 4, 1, "deadbeef00000003", 4, [1, 3, 1], 4, [1, 4]]
        : shardFile(file, fileIndex, 3),
    ),
  });
  assert.deepEqual(
    mergeCoverageShards(
      [...fourShards.slice(0, 3), uncoveredFourth],
      sampleDigest,
    ),
    [
      "crates/testkit-ports/src/f3.rs: coverage:uncovered-line (1 line(s) uncovered)",
    ],
  );
});
