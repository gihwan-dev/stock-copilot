import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import { EventEmitter } from "node:events";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../managed-temp.mjs";
import {
  dumpJustfile,
  renderLine,
  runnableRustTestArgs,
} from "../../check-list/list.mjs";
import {
  CACHE_PATHS,
  CACHE_SCHEMA_VERSION,
  MACOS_CACHE_PATHS,
  TRUSTED_REF,
  agedPaths,
  allPages,
  commitFromKey,
  computeLockHash,
  extractCargoProfileConfig,
  extractCoverageProfileFlags,
  extractJustfileCompileFlags,
  extractLinuxTestProfileFlags,
  extractMacosProfileFlags,
  extractProfileEnvFlags,
  guard,
  guardProblem,
  hasCompiledDependencies,
  lockHashes,
  normalizeCargoLock,
  provenanceProblem,
  prunable,
  prune,
  pruneStaleWorkspaceDeps,
  readWorkspaceMemberNames,
  restore,
} from "../build-cache.mjs";
import {
  MACOS_TAIL_LANES,
  decodeChunks,
  descendantPidsPostOrder,
  killProcessTree,
  macosTailCommands,
  parseProcessTable,
  runMacosTail,
  spawnBuffered,
} from "../gate-macos-tail.mjs";
import {
  MACOS_CACHE_ANCHOR_PACKAGES,
  MACOS_OPTIMIZED_EXTERNAL_PACKAGES,
  cargoArgs,
  macosCargoConfigArgs,
  macosClippyArgs,
  macosOnlyFilter,
  macosPackages,
  macosUnifiedPackages,
  nextestFilter,
  readExclusions,
} from "../linux/exclusions.mjs";
import { expectedParts, partProblems } from "../merge-gate-verdict.mjs";
import { WORKFLOWS } from "../remote-check.mjs";
import {
  APP_LINUX_WEIGHTS_FILE,
  DEFAULT_SHARD_WEIGHT,
  LINUX_HOOKS,
  LINUX_TEST,
  LINUX_TEST_OPTIMIZED_PACKAGES,
  LINUX_XTASK,
  MACOS_APP_TESTS_FILE,
  MACOS_HOOK_TESTS_FILE,
  MACOS_HOOKS,
  MACOS_ONLY,
  MACOS_RUST_APP,
  MACOS_RUST_APP_TESTS_FILE,
  PLATFORM_NEUTRAL,
  SCREEN_AUDIT,
  SCREEN_AUDIT_TESTS_FILE,
  linuxTestCargoConfigArgs,
  nextestArguments,
  nodeArguments,
  parseInvocation,
  platformFiles,
  readAppLinuxWeights,
  readMacosAppTests,
  readMacosHookTests,
  readMacosRustAppTests,
  readManifest,
  readScreenAuditTests,
  readScreenAuditWeights,
  shardFiles,
} from "../slow-tests.mjs";
import { darwinBuildArgs } from "../../sqlcipher/check.mjs";
import { genBindingsBuildArgs } from "../../generated-files/generated.mjs";
import {
  APP_LINUX_JOBS,
  APP_LINUX_SHARDS,
  GATE_APPROVAL_SKIPPED_JOBS,
  GATE_MACOS_SCOPE_CONDITION,
  GATE_NEEDS,
  GATE_PARTS,
  GATE_SCOPE_JOB,
  HOOKS_LINUX_JOBS,
  HOOKS_LINUX_PARTS,
  LINUX_COVERAGE_JOBS,
  LINUX_COVERAGE_PARTS,
  LINUX_PARTS,
  LINUX_TEST_JOBS,
  LINUX_TEST_PARTS,
  LINUX_XTASK_JOBS,
  LINUX_XTASK_PARTS,
  MASTER_APP_LINUX_JOBS,
  MASTER_EXTRA_JOBS,
  MASTER_HOOKS_LINUX_JOBS,
  MASTER_SCREEN_JOBS,
  PART_STEPS,
  PR_PARTS,
  SCREEN_JOBS,
  SCREEN_SHARDS,
} from "../split-jobs.mjs";
import { resolveComparisonBase } from "../require-base.mjs";
import {
  installActionSpec,
  installActionX64MutantsSpec,
  readTools,
} from "../tools.mjs";
import {
  MACOS_CACHE_PRUNE_CONDITION,
  MACOS_CACHE_SAVE_CONDITION,
  readPolicy,
  workflowFindings,
} from "../workflow-policy/check.mjs";
import { repoRoot } from "./signature-repo.mjs";

const CI_PATH = ".github/workflows/ci.yml";
const GATE_PATH = ".github/workflows/merge-gate.yml";
const readJson = (path) =>
  JSON.parse(readFileSync(join(repoRoot, path), "utf8"));
const ci = readJson(CI_PATH);
const gate = readJson(GATE_PATH);
const recipes = dumpJustfile(join(repoRoot, "justfile")).recipes;
const policy = readPolicy(repoRoot);
const toolSpec = installActionSpec(readTools(repoRoot));
const exclusions = readExclusions(repoRoot);
const lines = (name) => recipes[name].body.map(renderLine);
const names = (recipe) =>
  recipe.dependencies.map((dependency) => dependency.recipe);
const findings = (path, workflow) =>
  workflowFindings(
    path,
    `${JSON.stringify(workflow, undefined, 2)}\n`,
    policy,
    toolSpec,
  );
const runOf = (job, name) => job.steps.find((step) => step.name === name)?.run;

const NEXTEST = "node harness/ci/slow-tests.mjs {{quote(base)}} nextest";
const APP_TESTS =
  "node harness/ci/slow-tests.mjs {{quote(base)}} node 'apps/desktop/tests/*.test.mjs'";
const CLAUDE_HOOKS_TESTS =
  "node harness/ci/slow-tests.mjs {{quote(base)}} node 'harness/claude-hooks/tests/*.test.mjs'";
const COVERAGE = '"{{just_executable()}}" coverage-check';
const CLIPPY = '"{{just_executable()}}" clippy Cargo.toml';
const TEST_DIFF = '"{{just_executable()}}" test-diff {{quote(base)}}';
const SQLCIPHER_CHECK = "node harness/sqlcipher/check.mjs";
const MACOS_TAIL =
  'node harness/ci/gate-macos-tail.mjs "{{just_executable()}}" {{quote(base)}}';
const expandRecipeLines = (name) =>
  lines(name).flatMap((line) =>
    line === MACOS_TAIL ? macosTailCommands() : [line],
  );
const PREPARATION = new Set([
  "pnpm install --frozen-lockfile --ignore-scripts",
  "pnpm -C apps/desktop exec vite build",
  "node harness/ci/build-dist.mjs",
]);
const SAME_FORM = {
  [`${NEXTEST} ${MACOS_ONLY}`]: NEXTEST,
  [`${NEXTEST} ${LINUX_TEST} "--partition=hash:$1"`]: NEXTEST,
  [`${NEXTEST} ${LINUX_XTASK} "--partition=hash:$1"`]: NEXTEST,
  [`${APP_TESTS} ${MACOS_ONLY}`]: APP_TESTS,
  [`${APP_TESTS} ${MACOS_RUST_APP}`]: APP_TESTS,
  [`${APP_TESTS} ${SCREEN_AUDIT} "--shard=$1"`]: APP_TESTS,
  [`${APP_TESTS} ${PLATFORM_NEUTRAL} "--shard=$1"`]: APP_TESTS,
  [`${CLAUDE_HOOKS_TESTS} ${MACOS_HOOKS}`]: CLAUDE_HOOKS_TESTS,
  [`${CLAUDE_HOOKS_TESTS} ${LINUX_HOOKS}`]: CLAUDE_HOOKS_TESTS,
  '"{{just_executable()}}" clippy Cargo.toml $(node harness/ci/linux/exclusions.mjs cargo)':
    CLIPPY,
  '"{{just_executable()}}" clippy-packages Cargo.toml $(node harness/ci/linux/exclusions.mjs macos-clippy) $(node harness/ci/linux/exclusions.mjs macos-cargo-config)':
    CLIPPY,
  '"{{just_executable()}}" test-diff-linux {{quote(base)}}': TEST_DIFF,
  '"{{just_executable()}}" test-diff-macos {{quote(base)}}': TEST_DIFF,
};

const placements = () => {
  const locations = {
    "merge-gate-static": lines("gate-static"),
    "merge-gate-test-diff": lines("gate-test-diff-linux"),
    "merge-gate-macos": expandRecipeLines("gate-macos"),
    "merge-gate-screen": lines("gate-screen"),
    "merge-gate-app-linux": lines("gate-app-linux"),
    "merge-gate-hooks-linux-1": lines("gate-hooks-linux-1"),
    "linux-static": [
      ...lines("linux-clippy-check"),
      ...lines("hook-config-check"),
    ],
    "linux-arch": lines("linux-arch-check"),
    "linux-test": lines("linux-test-part"),
    "linux-test-xtask": lines("linux-test-xtask-part"),
    "linux-coverage": [COVERAGE],
  };
  const found = new Map();
  const unplaced = [];
  for (const [location, commands] of Object.entries(locations)) {
    for (const command of commands) {
      if (PREPARATION.has(command)) continue;
      const check = SAME_FORM[command] ?? command;
      found.set(check, [...(found.get(check) ?? []), location]);
    }
  }
  return { found, unplaced };
};

test("나눈 작업이 just check의 모든 단계를 빠짐없이 한 번씩 덮는다", () => {
  const checkLines = [...lines("check-ts"), ...lines("check-rust-body")];
  const { found } = placements();
  const expectedMultiple = new Map([
    [CLIPPY, ["merge-gate-macos", "linux-static"]],
    [TEST_DIFF, ["merge-gate-test-diff", "merge-gate-macos"]],
    [NEXTEST, ["merge-gate-macos", "linux-test", "linux-test-xtask"]],
    [
      APP_TESTS,
      [
        "merge-gate-macos",
        "merge-gate-macos",
        "merge-gate-screen",
        "merge-gate-app-linux",
      ],
    ],
    [CLAUDE_HOOKS_TESTS, ["merge-gate-macos", "merge-gate-hooks-linux-1"]],
    [SQLCIPHER_CHECK, ["merge-gate-macos", "linux-arch"]],
  ]);
  for (const command of checkLines) {
    if (PREPARATION.has(command)) {
      assert.ok(
        found.has(command) ||
          lines("gate-static").includes(command) ||
          lines("check-rust-setup").includes(command),
        command,
      );
      continue;
    }
    assert.deepEqual(
      found.get(command),
      expectedMultiple.get(command) ?? found.get(command),
      command,
    );
    assert.equal(
      found.get(command)?.length,
      expectedMultiple.get(command)?.length ?? 1,
      `${command}: ${JSON.stringify(found.get(command))}`,
    );
  }
  assert.deepEqual(found.get("node harness/tsc-violations/check.mjs"), [
    "merge-gate-macos",
  ]);
  assert.deepEqual(found.get("node harness/generated-files/check.mjs"), [
    "merge-gate-macos",
  ]);
  assert.deepEqual(lines("gate-macos"), [
    '"{{just_executable()}}" clippy-packages Cargo.toml $(node harness/ci/linux/exclusions.mjs macos-clippy) $(node harness/ci/linux/exclusions.mjs macos-cargo-config)',
    `${NEXTEST} ${MACOS_ONLY}`,
    MACOS_TAIL,
  ]);
  assert.deepEqual(macosTailCommands(), [
    SQLCIPHER_CHECK,
    "node harness/generated-files/check.mjs",
    '"{{just_executable()}}" test-diff-macos {{quote(base)}}',
    `${APP_TESTS} ${MACOS_RUST_APP}`,
    `${APP_TESTS} ${MACOS_ONLY}`,
    "node harness/tsc-violations/check.mjs",
    `${CLAUDE_HOOKS_TESTS} ${MACOS_HOOKS}`,
  ]);
  assert.equal("gate-macos-check" in recipes, false);
  assert.equal("gate-hooks-linux-2" in recipes, false);
  assert.deepEqual(lines("test-diff-macos"), [
    'cargo run --locked --quiet $(node harness/ci/linux/exclusions.mjs macos-cargo-config) --package xtask -- test-diff-selected "$1" $(node harness/ci/linux/exclusions.mjs macos-packages) $(node harness/ci/linux/exclusions.mjs macos-cargo-config)',
  ]);
  const offendingRecipeLines = Object.entries(recipes).flatMap(
    ([name, recipe]) =>
      recipe.body
        .map(renderLine)
        .filter((line) => line.includes("target/") || line.includes("{{path}}"))
        .map((line) => `${name}: ${line}`),
  );
  assert.deepEqual(offendingRecipeLines, []);
  const distSandbox = mkdtempSync(join(tmpdir(), "sqlcipher-dist-"));
  try {
    assert.deepEqual(darwinBuildArgs(distSandbox, exclusions), [
      "build",
      "--locked",
      "-p",
      "store-sqlite",
      "--message-format=json",
    ]);
    assert.deepEqual(genBindingsBuildArgs(distSandbox, exclusions), [
      "build",
      "--locked",
      "--quiet",
      "--package",
      "src-tauri",
      "--bin",
      "gen-bindings",
    ]);
    mkdirSync(join(distSandbox, "apps", "desktop", "dist"), {
      recursive: true,
    });
    assert.deepEqual(darwinBuildArgs(distSandbox, exclusions), [
      "build",
      "--locked",
      "--lib",
      "--tests",
      ...macosClippyArgs(exclusions),
      ...macosCargoConfigArgs(),
      "--message-format=json",
    ]);
    assert.deepEqual(genBindingsBuildArgs(distSandbox, exclusions), [
      "build",
      "--locked",
      "--quiet",
      "--bin",
      "gen-bindings",
      "--tests",
      ...macosClippyArgs(exclusions),
      ...macosCargoConfigArgs(),
    ]);
  } finally {
    rmSync(distSandbox, { recursive: true, force: true });
  }
  const masterPushCondition =
    "github.event_name == 'push' && github.ref == 'refs/heads/master'";
  const masterPushJobs = Object.entries(ci.jobs).filter(
    ([name, job]) =>
      job.if === undefined ||
      job.if === masterPushCondition ||
      name === "linux",
  );
  const masterDirectCommands = new Map();
  const masterShards = new Map();
  const recordMasterCommand = (command, jobName) => {
    if (PREPARATION.has(command)) return;
    masterDirectCommands.set(command, [
      ...(masterDirectCommands.get(command) ?? []),
      jobName,
    ]);
  };
  const recordMasterShard = (kind, shard, jobName) => {
    masterShards.set(kind, [
      ...(masterShards.get(kind) ?? []),
      { shard, jobName },
    ]);
  };
  for (const [jobName, job] of masterPushJobs) {
    for (const step of job.steps) {
      const command = String(step.run ?? "");
      if (command === "just linux-clippy-check") {
        for (const item of lines("linux-clippy-check"))
          recordMasterCommand(item, jobName);
      } else if (command === "just hook-config-check") {
        for (const item of lines("hook-config-check"))
          recordMasterCommand(item, jobName);
      } else if (command === "just linux-arch-check") {
        for (const item of lines("linux-arch-check"))
          recordMasterCommand(item, jobName);
      } else if (command === "node harness/ci/coverage-shard.mjs merge") {
        recordMasterShard("coverage-merge", "merge", jobName);
      } else {
        const gateMatch =
          /^just base="\$BASE" check-gate ([a-z0-9-]+)(?: ([0-9]+\/[0-9]+))?$/u.exec(
            command,
          );
        if (gateMatch) {
          const [, part, shard] = gateMatch;
          for (const item of expandRecipeLines(`gate-${part}`))
            recordMasterCommand(item, jobName);
          if (shard) recordMasterShard(`gate-${part}`, shard, jobName);
          continue;
        }
        const testMatch =
          /^node harness\/ci\/linux\/offline\.mjs just base="\$BASE" (linux-test(?:-xtask)?-part) ([0-9]+\/[0-9]+)$/u.exec(
            command,
          );
        if (testMatch) {
          const [, recipeName, shard] = testMatch;
          for (const item of lines(recipeName))
            recordMasterCommand(item, jobName);
          recordMasterShard(recipeName, shard, jobName);
          continue;
        }
        const coverageMatch =
          /^node harness\/ci\/linux\/offline\.mjs just coverage-check --shard ([0-9]+\/[0-9]+) --write target\/coverage\/shard\.json$/u.exec(
            command,
          );
        if (coverageMatch) {
          recordMasterCommand(COVERAGE, jobName);
          recordMasterShard("coverage-check", coverageMatch[1], jobName);
        }
      }
    }
  }
  const splitCommands = new Set([
    CLIPPY,
    TEST_DIFF,
    NEXTEST,
    COVERAGE,
    SQLCIPHER_CHECK,
    APP_TESTS,
    CLAUDE_HOOKS_TESTS,
  ]);
  const masterMissingNonSplit = checkLines
    .filter(
      (command) => !PREPARATION.has(command) && !splitCommands.has(command),
    )
    .filter((command) => !masterDirectCommands.has(command));
  assert.deepEqual(masterMissingNonSplit, []);
  assert.deepEqual(
    masterDirectCommands.get(
      '"{{just_executable()}}" clippy Cargo.toml $(node harness/ci/linux/exclusions.mjs cargo)',
    ),
    ["linux-static"],
  );
  assert.deepEqual(
    masterDirectCommands.get(
      '"{{just_executable()}}" clippy-packages Cargo.toml $(node harness/ci/linux/exclusions.mjs macos-clippy) $(node harness/ci/linux/exclusions.mjs macos-cargo-config)',
    ),
    ["macos"],
  );
  assert.deepEqual(
    masterDirectCommands.get(
      '"{{just_executable()}}" test-diff-linux {{quote(base)}}',
    ),
    ["master-static"],
  );
  assert.deepEqual(
    masterDirectCommands.get(
      '"{{just_executable()}}" test-diff-macos {{quote(base)}}',
    ),
    ["macos"],
  );
  assert.deepEqual(masterDirectCommands.get(`${NEXTEST} ${MACOS_ONLY}`), [
    "macos",
  ]);
  assert.deepEqual(
    (masterShards.get("linux-test-part") ?? []).map((entry) => entry.shard),
    Array.from(
      { length: LINUX_TEST_PARTS },
      (_, index) => `${index + 1}/${LINUX_TEST_PARTS}`,
    ),
  );
  assert.deepEqual(
    (masterShards.get("linux-test-xtask-part") ?? []).map(
      (entry) => entry.shard,
    ),
    Array.from(
      { length: LINUX_XTASK_PARTS },
      (_, index) => `${index + 1}/${LINUX_XTASK_PARTS}`,
    ),
  );
  assert.deepEqual(
    (masterShards.get("coverage-check") ?? []).map((entry) => entry.shard),
    Array.from(
      { length: LINUX_COVERAGE_PARTS },
      (_, index) => `${index + 1}/${LINUX_COVERAGE_PARTS}`,
    ),
  );
  assert.deepEqual(masterShards.get("coverage-merge"), [
    { shard: "merge", jobName: "linux" },
  ]);
  assert.deepEqual(masterDirectCommands.get(SQLCIPHER_CHECK), [
    "linux-arch",
    "macos",
  ]);
  assert.deepEqual(masterDirectCommands.get(`${APP_TESTS} ${MACOS_RUST_APP}`), [
    "macos",
  ]);
  assert.deepEqual(masterDirectCommands.get(`${APP_TESTS} ${MACOS_ONLY}`), [
    "macos",
  ]);
  assert.deepEqual(
    (masterShards.get("gate-screen") ?? []).map((entry) => entry.shard),
    Array.from(
      { length: SCREEN_SHARDS },
      (_, index) => `${index + 1}/${SCREEN_SHARDS}`,
    ),
  );
  assert.deepEqual(
    (masterShards.get("gate-app-linux") ?? []).map((entry) => entry.shard),
    Array.from(
      { length: APP_LINUX_SHARDS },
      (_, index) => `${index + 1}/${APP_LINUX_SHARDS}`,
    ),
  );
  assert.deepEqual(
    masterDirectCommands.get(`${CLAUDE_HOOKS_TESTS} ${MACOS_HOOKS}`),
    ["macos"],
  );
  assert.deepEqual(
    masterDirectCommands.get(`${CLAUDE_HOOKS_TESTS} ${LINUX_HOOKS}`),
    MASTER_HOOKS_LINUX_JOBS,
  );
  assert.deepEqual(
    masterDirectCommands.get(
      "node --test 'harness/codex-hooks/tests/*.test.mjs'",
    ),
    MASTER_HOOKS_LINUX_JOBS,
  );
  assert.deepEqual(
    masterDirectCommands.get(
      "node --test 'harness/antigravity-hooks/tests/*.test.mjs'",
    ),
    MASTER_HOOKS_LINUX_JOBS,
  );
  assert.deepEqual(
    masterDirectCommands.get(
      "node harness/ci/slow-tests.mjs {{quote(base)}} node 'harness/ci/tests/*.test.mjs'",
    ),
    MASTER_HOOKS_LINUX_JOBS,
  );
  assert.equal(LINUX_PARTS.length + MASTER_EXTRA_JOBS.length, 18);
  assert.deepEqual(names(recipes["gate-macos"]), [
    "check-node",
    "require-base-node",
    "check-rust-setup",
  ]);
  const extra = [...found.keys()].filter(
    (command) => !checkLines.includes(command),
  );
  assert.deepEqual(extra, []);
  assert.equal(
    checkLines.filter((command) => !PREPARATION.has(command)).length,
    [...found.keys()].length,
  );
});

test("nextest는 Linux 조각과 xtask 및 macOS 전용 범위로 겹치지 않게 나뉜다", () => {
  assert.deepEqual(lines("linux-test-part"), [
    `${NEXTEST} ${LINUX_TEST} "--partition=hash:$1"`,
  ]);
  assert.deepEqual(lines("linux-test-xtask-part"), [
    `${NEXTEST} ${LINUX_XTASK} "--partition=hash:$1"`,
  ]);
  const optimizedProfile = [
    { env: ["CARGO_PROFILE_DEV_DEBUG_ASSERTIONS", "true"] },
    { env: ["CARGO_PROFILE_DEV_OPT_LEVEL", "1"] },
    { env: ["CARGO_PROFILE_DEV_OVERFLOW_CHECKS", "true"] },
    { env: ["CARGO_PROFILE_TEST_DEBUG_ASSERTIONS", "true"] },
    { env: ["CARGO_PROFILE_TEST_OPT_LEVEL", "1"] },
    { env: ["CARGO_PROFILE_TEST_OVERFLOW_CHECKS", "true"] },
  ];
  assert.deepEqual(
    recipes["linux-test-part"].attributes,
    recipes["linux-test"].attributes,
  );
  assert.deepEqual(recipes["linux-test-xtask-part"].attributes, [
    ...optimizedProfile,
    ...recipes["linux-test"].attributes,
  ]);
  assert.deepEqual(recipes["gate-test-diff-linux"].attributes, []);
  assert.deepEqual(LINUX_TEST_OPTIMIZED_PACKAGES, [
    "domain",
    "rust_decimal",
    "time",
  ]);
  assert.deepEqual(linuxTestCargoConfigArgs(), [
    "--config",
    "profile.dev.package.domain.opt-level=1",
    "--config",
    "profile.dev.package.domain.debug-assertions=true",
    "--config",
    "profile.dev.package.domain.overflow-checks=true",
    "--config",
    "profile.dev.package.rust_decimal.opt-level=1",
    "--config",
    "profile.dev.package.rust_decimal.debug-assertions=true",
    "--config",
    "profile.dev.package.rust_decimal.overflow-checks=true",
    "--config",
    "profile.dev.package.time.opt-level=1",
    "--config",
    "profile.dev.package.time.debug-assertions=true",
    "--config",
    "profile.dev.package.time.overflow-checks=true",
  ]);
  assert.equal(
    linuxTestCargoConfigArgs().some((arg) => arg.includes("profile.test.")),
    false,
  );
  assert.deepEqual(names(recipes["linux-test-part"]).slice(0, 2), [
    "check-node",
    "require-base-node",
  ]);
  assert.deepEqual(
    recipes["gate-macos"].attributes,
    recipes["check-rust-body"].attributes,
  );
  assert.deepEqual(recipes["clippy-packages"].attributes, []);
  assert.deepEqual(recipes["test-diff-macos"].attributes, []);
  const crates = exclusions.crates.map((entry) => `package(${entry.name})`);
  const linuxFilter = nextestFilter(exclusions);
  assert.ok(linuxFilter.startsWith("not ("));
  assert.equal(
    macosOnlyFilter(exclusions),
    [...crates, linuxFilter.slice("not ".length)].join(" | "),
  );
  assert.deepEqual(
    cargoArgs(exclusions),
    exclusions.crates.flatMap((entry) => ["--exclude", entry.name]),
  );
  assert.deepEqual(
    macosClippyArgs(exclusions),
    macosUnifiedPackages(exclusions).flatMap((name) => ["--package", name]),
  );
  assert.deepEqual(
    macosPackages(exclusions),
    [
      ...new Set([
        ...exclusions.crates.map((entry) => entry.name),
        ...exclusions.tests.map((entry) => entry.package),
      ]),
    ].sort(),
  );
  assert.deepEqual(MACOS_CACHE_ANCHOR_PACKAGES, []);
  assert.deepEqual(
    macosUnifiedPackages(exclusions),
    [
      ...new Set([
        ...macosPackages(exclusions),
        ...MACOS_CACHE_ANCHOR_PACKAGES,
      ]),
    ].sort(),
  );
  assert.equal(macosUnifiedPackages(exclusions).includes("domain"), false);
  const resolvedFeatures = (args) => {
    const result = spawnSync(
      "cargo",
      [
        "tree",
        "--locked",
        "--target",
        "aarch64-apple-darwin",
        ...args,
        "-f",
        "{p} [{f}]",
        "--prefix",
        "none",
      ],
      { cwd: repoRoot, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
    );
    assert.equal(result.status, 0, result.stderr);
    return new Set(
      result.stdout
        .split("\n")
        .map((line) => line.replace(/ \(\*\)$/u, "").trim())
        .filter((line) => line !== "" && !line.includes(`(${repoRoot}/`)),
    );
  };
  const extractPackageArgs = (args) => {
    const picked = [];
    for (let index = 0; index < args.length; index += 1) {
      if (args[index] === "--package" || args[index] === "-p") {
        picked.push("--package", args[index + 1]);
        index += 1;
      }
    }
    return picked;
  };
  const macosFeatures = resolvedFeatures(macosClippyArgs(exclusions));
  assert.ok(macosFeatures.size > 0);
  const distRoot = mkdtempSync(join(tmpdir(), "macos-features-dist-"));
  try {
    mkdirSync(join(distRoot, "apps", "desktop", "dist"), { recursive: true });
    const stepPackageArgs = {
      sqlcipher: extractPackageArgs(darwinBuildArgs(distRoot, exclusions)),
      genBindings: extractPackageArgs(
        genBindingsBuildArgs(distRoot, exclusions),
      ),
      checkList: extractPackageArgs(runnableRustTestArgs(repoRoot, "darwin")),
      nextest: extractPackageArgs(
        nextestArguments(
          { groups: {}, node: [], nextest: [] },
          { kind: "gate", changed: [] },
          macosOnlyFilter(exclusions),
          macosUnifiedPackages(exclusions),
        ).args,
      ),
    };
    for (const [label, pkgArgs] of Object.entries(stepPackageArgs)) {
      assert.ok(pkgArgs.length > 0, label);
      assert.deepEqual(resolvedFeatures(pkgArgs), macosFeatures, label);
    }
    assert.ok(
      lines("test-diff-macos").some((line) =>
        line.includes(
          'test-diff-selected "$1" $(node harness/ci/linux/exclusions.mjs macos-packages) $(node harness/ci/linux/exclusions.mjs macos-cargo-config)',
        ),
      ),
    );
    const cliMacosPackages = spawnSync(
      process.execPath,
      ["harness/ci/linux/exclusions.mjs", "macos-packages"],
      { cwd: repoRoot, encoding: "utf8" },
    );
    assert.equal(cliMacosPackages.status, 0, cliMacosPackages.stderr);
    const cliPackageArgs = cliMacosPackages.stdout
      .trim()
      .split(/\s+/u)
      .filter((name) => name !== "")
      .flatMap((name) => ["--package", name]);
    assert.deepEqual(resolvedFeatures(cliPackageArgs), macosFeatures);
    assert.notDeepEqual(
      resolvedFeatures(["--package", "store-sqlite"]),
      macosFeatures,
    );
    assert.notDeepEqual(
      resolvedFeatures(["--package", "src-tauri"]),
      macosFeatures,
    );
  } finally {
    rmSync(distRoot, { recursive: true, force: true });
  }
  const darwinMetadata = spawnSync(
    "cargo",
    [
      "metadata",
      "--locked",
      "--filter-platform",
      "aarch64-apple-darwin",
      "--format-version",
      "1",
    ],
    { cwd: repoRoot, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  );
  assert.equal(darwinMetadata.status, 0, darwinMetadata.stderr);
  const darwinParsed = JSON.parse(darwinMetadata.stdout);
  const darwinMembers = new Set(
    darwinParsed.packages
      .filter((pkg) => darwinParsed.workspace_members.includes(pkg.id))
      .map((pkg) => pkg.name),
  );
  for (const name of macosUnifiedPackages(exclusions)) {
    assert.ok(darwinMembers.has(name), name);
  }
  const darwinResolvedNames = new Set(
    darwinParsed.packages
      .filter((pkg) =>
        darwinParsed.resolve.nodes.some((node) => node.id === pkg.id),
      )
      .map((pkg) => pkg.name),
  );
  assert.ok(darwinResolvedNames.has("objc2"));
  assert.ok(darwinResolvedNames.has("security-framework"));
  const manifest = { groups: {}, node: [], nextest: [] };
  assert.deepEqual(
    nextestArguments(manifest, { kind: "gate", changed: [] }, "package(x)", [
      "a",
      "b",
    ]).args,
    [
      "nextest",
      "run",
      "--package",
      "a",
      "--package",
      "b",
      "--locked",
      "-E",
      "package(x)",
    ],
  );
  assert.deepEqual(
    nextestArguments(
      manifest,
      { kind: "gate", changed: [] },
      linuxFilter,
      "xtask",
      "hash:1/2",
    ).args,
    [
      "nextest",
      "run",
      "--package",
      "xtask",
      "--locked",
      "-E",
      linuxFilter,
      "--partition",
      "hash:1/2",
    ],
  );
  const slow = {
    groups: {},
    node: [],
    nextest: [{ binary: "b", name: "t", triggers: ["a/"], reason: "r" }],
  };
  assert.deepEqual(
    nextestArguments(slow, { kind: "gate", changed: [] }, "package(x)").args,
    [
      "nextest",
      "run",
      "--workspace",
      "--locked",
      "-E",
      "(package(x)) & (not ((binary_id(b) & test(=t))))",
    ],
  );
  assert.deepEqual(
    parseInvocation(["b", "nextest", LINUX_XTASK, "--partition=hash:1/2"]),
    {
      selector: "b",
      kind: "nextest",
      macosOnly: "no",
      linuxXtask: "yes",
      linuxTest: "no",
      partition: "hash:1/2",
    },
  );
  assert.deepEqual(
    parseInvocation(["b", "nextest", LINUX_TEST, "--partition=hash:2/3"]),
    {
      selector: "b",
      kind: "nextest",
      macosOnly: "no",
      linuxXtask: "no",
      linuxTest: "yes",
      partition: "hash:2/3",
    },
  );
  assert.deepEqual(runnableRustTestArgs(repoRoot, "darwin"), [
    "nextest",
    "list",
    "--locked",
    ...macosClippyArgs(exclusions),
    ...macosCargoConfigArgs(),
    "--message-format",
    "json",
  ]);
  assert.deepEqual(runnableRustTestArgs(repoRoot, "linux"), [
    "nextest",
    "list",
    "--locked",
    "--package",
    "xtask",
    "--message-format",
    "json",
  ]);
  const realManifest = readManifest(repoRoot);
  const storeSlow = realManifest.nextest.filter(
    (entry) => entry.binary === "store-sqlite",
  );
  assert.equal(storeSlow.length, 20);
  const macosUnrelated = nextestArguments(
    realManifest,
    { kind: "gate", changed: ["docs/design.md"] },
    macosOnlyFilter(exclusions),
    macosUnifiedPackages(exclusions),
  );
  assert.deepEqual(
    macosUnrelated.args.slice(
      0,
      2 + macosUnifiedPackages(exclusions).length * 2,
    ),
    ["nextest", "run", ...macosClippyArgs(exclusions)],
  );
  for (const entry of storeSlow) {
    assert.ok(
      macosUnrelated.deferred.some((item) => item.name === entry.name),
      entry.name,
    );
    assert.ok(
      macosUnrelated.args
        .at(-1)
        .includes(`binary_id(store-sqlite) & test(=${entry.name})`),
      entry.name,
    );
  }
  const linuxXtaskUnrelated = nextestArguments(
    realManifest,
    { kind: "gate", changed: ["docs/design.md"] },
    linuxFilter,
    "xtask",
    "hash:1/2",
  );
  assert.equal(
    linuxXtaskUnrelated.deferred.some(
      (entry) => entry.binary === "store-sqlite",
    ),
    false,
  );
  assert.equal(
    linuxXtaskUnrelated.args.join(" ").includes("store-sqlite"),
    false,
  );
  const linuxExcluded = [
    ...exclusions.crates.map((entry) => entry.name),
    "xtask",
  ];
  const linuxTestSlow = realManifest.nextest.filter(
    (entry) => !linuxExcluded.includes(entry.binary.split("::")[0]),
  );
  assert.equal(linuxTestSlow.length, 4);
  const linuxTestConfigArgs = linuxTestCargoConfigArgs();
  const linuxTestUnrelated = nextestArguments(
    realManifest,
    { kind: "gate", changed: ["docs/design.md"] },
    linuxFilter,
    undefined,
    "hash:3/3",
    linuxExcluded,
    linuxTestConfigArgs,
  );
  assert.deepEqual(
    linuxTestUnrelated.args.slice(
      0,
      4 + linuxExcluded.length * 2 + linuxTestConfigArgs.length,
    ),
    [
      "nextest",
      "run",
      "--workspace",
      "--locked",
      ...linuxExcluded.flatMap((name) => ["--exclude", name]),
      ...linuxTestConfigArgs,
    ],
  );
  assert.deepEqual(linuxTestUnrelated.args.slice(-2), [
    "--partition",
    "hash:3/3",
  ]);
  const linuxTestFilter =
    linuxTestUnrelated.args[linuxTestUnrelated.args.indexOf("-E") + 1];
  for (const entry of linuxTestSlow) {
    assert.ok(
      linuxTestUnrelated.deferred.some((item) => item.name === entry.name),
      entry.name,
    );
    assert.ok(
      linuxTestFilter.includes(
        `binary_id(${entry.binary}) & test(=${entry.name})`,
      ),
      entry.name,
    );
  }
  assert.equal(linuxTestFilter.includes("binary_id(store-sqlite)"), false);
  assert.equal(linuxTestFilter.includes("binary_id(xtask::bin/xtask)"), false);
  const linuxTestDomain = nextestArguments(
    realManifest,
    { kind: "gate", changed: ["crates/domain/src/lib.rs"] },
    linuxFilter,
    undefined,
    "hash:3/3",
    linuxExcluded,
  );
  assert.deepEqual(linuxTestDomain.deferred, []);
  assert.equal(linuxTestDomain.run.length, linuxTestSlow.length);
  assert.deepEqual(linuxTestDomain.args.slice(-4), [
    "-E",
    linuxFilter,
    "--partition",
    "hash:3/3",
  ]);
  const walkRust = (directory) =>
    readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
      const full = join(directory, entry.name);
      return entry.isDirectory()
        ? entry.name === "target" || entry.name === "node_modules"
          ? []
          : walkRust(full)
        : entry.name.endsWith(".rs")
          ? [full]
          : [];
    });
  const macosCratePaths = new Set(
    darwinParsed.packages
      .filter((pkg) =>
        exclusions.crates.some((entry) => entry.name === pkg.name),
      )
      .map((pkg) => join(pkg.manifest_path, "..")),
  );
  const macosTestFiles = walkRust(join(repoRoot, "crates")).filter((file) => {
    if ([...macosCratePaths].some((prefix) => file.startsWith(`${prefix}/`))) {
      return false;
    }
    const text = readFileSync(file, "utf8");
    return (
      /#\[cfg\([^)]*target_os\s*=\s*"macos"[^)]*\)\]/u.test(text) &&
      /#\[(?:tokio::)?test\b/u.test(text)
    );
  });
  assert.deepEqual(macosTestFiles, []);
});

test("앱 테스트 조각은 같은 글롭을 1부터 N까지 나눠 모두 돈다", () => {
  const manifest = { groups: {}, node: [], nextest: [] };
  assert.deepEqual(
    nodeArguments(manifest, { kind: "gate", changed: [] }, "a/*.mjs", "2/3")
      .args,
    ["--test", "--test-shard=2/3", "a/*.mjs"],
  );
  assert.deepEqual(parseInvocation(["b", "node", "g", "--shard=1/3"]), {
    selector: "b",
    kind: "node",
    glob: "g",
    platform: undefined,
    shard: "1/3",
  });
  assert.deepEqual(
    parseInvocation(["b", "node", "g", PLATFORM_NEUTRAL, "--shard=1/3"]),
    {
      selector: "b",
      kind: "node",
      glob: "g",
      platform: PLATFORM_NEUTRAL,
      shard: "1/3",
    },
  );
  assert.deepEqual(
    nodeArguments(manifest, { kind: "gate", changed: [] }, "a/*.mjs", "1/2", [
      "a/x.mjs",
    ]).args,
    ["--test", "--test-shard=1/2", "a/x.mjs"],
  );
  for (const bad of [
    ["b", "node", "g", "--shard=4/3"],
    ["b", "node", "g", "--shard=0/3"],
    ["b", "node", "g", "x"],
    ["b", "node", "g", "--shard=1/3", MACOS_ONLY],
    ["b", "node", "g", MACOS_ONLY, PLATFORM_NEUTRAL],
    ["b", "nextest", "--other"],
    ["b", "nextest", MACOS_ONLY, "x"],
  ])
    assert.equal(parseInvocation(bad), undefined, bad.join(" "));
  assert.deepEqual(
    SCREEN_JOBS.map((name) => [
      gate.jobs[name]["runs-on"],
      runOf(gate.jobs[name], "just check-gate screen"),
    ]),
    Array.from({ length: SCREEN_SHARDS }, (_, index) => [
      "ubuntu-24.04",
      `just base="$BASE" check-gate screen ${index + 1}/${SCREEN_SHARDS}`,
    ]),
  );
  assert.deepEqual(
    APP_LINUX_JOBS.map((name) => [
      gate.jobs[name]["runs-on"],
      runOf(gate.jobs[name], "just check-gate app-linux"),
    ]),
    Array.from({ length: APP_LINUX_SHARDS }, (_, index) => [
      "ubuntu-24.04-arm",
      `just base="$BASE" check-gate app-linux ${index + 1}/${APP_LINUX_SHARDS}`,
    ]),
  );
  const tests = ci.jobs;
  assert.deepEqual(
    LINUX_TEST_JOBS.map((name) =>
      runOf(tests[name], "linux tests without network"),
    ),
    Array.from(
      { length: LINUX_TEST_PARTS },
      (_, index) =>
        `node harness/ci/linux/offline.mjs just base="$BASE" linux-test-part ${index + 1}/${LINUX_TEST_PARTS}`,
    ),
  );
  assert.deepEqual(
    LINUX_XTASK_JOBS.map((name) =>
      runOf(tests[name], "linux xtask tests without network"),
    ),
    Array.from(
      { length: LINUX_XTASK_PARTS },
      (_, index) =>
        `node harness/ci/linux/offline.mjs just base="$BASE" linux-test-xtask-part ${index + 1}/${LINUX_XTASK_PARTS}`,
    ),
  );
});

test("check-gate는 just check와 같은 임시 폴더 감사 아래에서 조각 레시피를 돈다", () => {
  assert.deepEqual(names(recipes["check-gate"]), names(recipes.check));
  assert.deepEqual(recipes["check-gate"].attributes, recipes.check.attributes);
  assert.deepEqual(
    lines("check-gate"),
    lines("check").map((line) =>
      line.replace(" check-audited", ' "gate-$1" "${@:2}"'),
    ),
  );
  for (const name of ["gate-static"])
    assert.deepEqual(names(recipes[name]).slice(0, 2), [
      "check-node",
      "require-base",
    ]);
  for (const name of [
    "gate-test-diff-linux",
    "gate-macos",
    "gate-screen",
    "gate-app-linux",
    "gate-hooks-linux-1",
  ])
    assert.deepEqual(names(recipes[name]).slice(0, 2), [
      "check-node",
      "require-base-node",
    ]);
  assert.equal(resolveComparisonBase(repoRoot, "HEAD").problem, undefined);
  assert.ok(resolveComparisonBase(repoRoot, "master").problem !== undefined);
  assert.ok(
    resolveComparisonBase(repoRoot, "0".repeat(40)).problem !== undefined,
  );
  assert.deepEqual(names(recipes["check-audited"]), [
    "check-node",
    "require-base",
    "check-ts",
    "check-rust-body",
  ]);
});

test("워크플로는 나눈 작업을 정해진 러너에서 돌리고 닫힌 집계 작업이 모두를 받는다", () => {
  assert.deepEqual(Object.keys(gate.jobs), [...GATE_NEEDS, "merge-gate"]);
  assert.deepEqual(
    Object.keys(ci.jobs).filter((name) => name.startsWith("linux")),
    [...LINUX_PARTS, "linux"],
  );
  const runners = {
    [GATE_SCOPE_JOB]: "ubuntu-24.04-arm",
    "merge-gate-static": "ubuntu-24.04-arm",
    "merge-gate-test-diff": "ubuntu-24.04-arm",
    "merge-gate-macos": "macos-15",
    ...Object.fromEntries(SCREEN_JOBS.map((name) => [name, "ubuntu-24.04"])),
    ...Object.fromEntries(
      APP_LINUX_JOBS.map((name) => [name, "ubuntu-24.04-arm"]),
    ),
    "merge-gate-hooks-linux-1": "ubuntu-24.04",
  };
  for (const name of GATE_NEEDS)
    assert.equal(gate.jobs[name]["runs-on"], runners[name], name);
  assert.equal(
    GATE_PARTS.filter((name) => gate.jobs[name]["runs-on"] === "macos-15")
      .length,
    1,
  );
  for (const name of GATE_PARTS) {
    const main = gate.jobs[name].steps.at(-2);
    assert.ok(
      main.run.startsWith('just base="$BASE" check-gate '),
      `${name}: ${main.run}`,
    );
  }
  assert.equal(
    runOf(gate.jobs["merge-gate-static"], "just check-gate static"),
    'just base="$BASE" check-gate static',
  );
  assert.equal(
    runOf(gate.jobs["merge-gate-test-diff"], "just check-gate test-diff-linux"),
    'just base="$BASE" check-gate test-diff-linux',
  );
  assert.equal(
    runOf(gate.jobs["merge-gate-macos"], "just check-gate macos"),
    'just base="$BASE" check-gate macos',
  );
  assert.equal(APP_LINUX_SHARDS, 2);
  assert.equal(HOOKS_LINUX_PARTS, 1);
  assert.equal(LINUX_COVERAGE_PARTS, 4);
  assert.equal(
    runOf(
      gate.jobs["merge-gate-hooks-linux-1"],
      "just check-gate hooks-linux-1",
    ),
    'just base="$BASE" check-gate hooks-linux-1',
  );
  for (const name of ["macos", ...MASTER_EXTRA_JOBS]) {
    assert.equal(
      ci.jobs[name].if,
      "github.event_name == 'push' && github.ref == 'refs/heads/master'",
      name,
    );
    assert.ok(
      ci.jobs[name].steps.every(
        (step) =>
          step.name !== "branch checkout" &&
          !String(step.run ?? "").includes("branch-checkout.mjs"),
      ),
      `${name}: master push jobs must not invoke branch-checkout.mjs`,
    );
  }
  assert.equal(ci.jobs["master-static"]["runs-on"], "ubuntu-24.04-arm");
  assert.equal(
    runOf(ci.jobs["master-static"], "just check-gate static"),
    'just base="$BASE" check-gate static',
  );
  assert.equal(
    runOf(ci.jobs["master-static"], "just check-gate test-diff-linux"),
    'just base="$BASE" check-gate test-diff-linux',
  );
  for (const [index, name] of MASTER_SCREEN_JOBS.entries()) {
    assert.equal(ci.jobs[name]["runs-on"], "ubuntu-24.04", name);
    assert.equal(
      runOf(ci.jobs[name], "just check-gate screen"),
      `just base="$BASE" check-gate screen ${index + 1}/${SCREEN_SHARDS}`,
    );
  }
  for (const [index, name] of MASTER_APP_LINUX_JOBS.entries()) {
    assert.equal(ci.jobs[name]["runs-on"], "ubuntu-24.04-arm", name);
    assert.equal(
      runOf(ci.jobs[name], "just check-gate app-linux"),
      `just base="$BASE" check-gate app-linux ${index + 1}/${APP_LINUX_SHARDS}`,
    );
  }
  for (const [index, name] of MASTER_HOOKS_LINUX_JOBS.entries()) {
    assert.equal(ci.jobs[name]["runs-on"], "ubuntu-24.04", name);
    assert.equal(
      runOf(ci.jobs[name], `just check-gate hooks-linux-${index + 1}`),
      `just base="$BASE" check-gate hooks-linux-${index + 1}`,
    );
  }
  for (const name of LINUX_XTASK_JOBS) {
    assert.equal(ci.jobs[name]["runs-on"], "ubuntu-24.04", name);
    assert.equal(
      ci.jobs[name].steps.find((step) => step.name === "tools").with.tool,
      installActionX64MutantsSpec(readTools(repoRoot)),
      name,
    );
  }
  assert.equal(LINUX_PARTS.length + Object.keys(PR_PARTS).length, 18);
  assert.equal(
    gate.jobs["merge-gate-hooks-linux-1"].steps.find(
      (step) => step.name === "tools",
    ).with.tool,
    installActionX64MutantsSpec(readTools(repoRoot)),
  );
  for (const name of [
    "linux-static",
    "linux-arch",
    ...LINUX_TEST_JOBS,
    ...LINUX_COVERAGE_JOBS,
  ]) {
    assert.ok(
      ci.jobs[name].steps.every((step) => step.name !== "cargo-mutants"),
      name,
    );
  }
  for (const name of [...SCREEN_JOBS, ...APP_LINUX_JOBS, ...HOOKS_LINUX_JOBS]) {
    assert.ok(
      gate.jobs[name].steps.every(
        (step) => !String(step.uses ?? "").startsWith("actions/cache/"),
      ),
      name,
    );
  }
  assert.equal(
    runOf(ci.jobs["linux-static"], "linux clippy check"),
    "just linux-clippy-check",
  );
  assert.equal(
    runOf(ci.jobs["linux-arch"], "linux arch check"),
    "just linux-arch-check",
  );
  assert.equal(
    runOf(ci.jobs["linux-static"], "hook config and hashes"),
    "just hook-config-check",
  );
  assert.deepEqual(
    LINUX_COVERAGE_JOBS.map((name) => [
      runOf(ci.jobs[name], "linux coverage without network"),
      runOf(ci.jobs[name], "coverage shard emit"),
    ]),
    Array.from({ length: LINUX_COVERAGE_PARTS }, (_, index) => [
      `node harness/ci/linux/offline.mjs just coverage-check --shard ${index + 1}/${LINUX_COVERAGE_PARTS} --write target/coverage/shard.json`,
      "node harness/ci/coverage-shard.mjs emit target/coverage/shard.json",
    ]),
  );
  assert.equal(
    runOf(ci.jobs["linux-visual"], "container visual regression"),
    "node harness/ci/visual.mjs",
  );
  for (const [workflow, file, aggregate, parts] of [
    [gate, "merge-gate.yml", "merge-gate", GATE_NEEDS],
    [ci, "ci.yml", "linux", LINUX_PARTS],
  ]) {
    for (const name of parts) {
      const job = workflow.jobs[name];
      const expectedOutputs = LINUX_COVERAGE_JOBS.includes(name)
        ? {
            heavy: "${{ steps.scope.outputs.heavy }}",
            checked: "${{ steps.checked.outputs.checked }}",
            coverage: "${{ steps.coverage.outputs.shard }}",
          }
        : {
            heavy: "${{ steps.scope.outputs.heavy }}",
            checked: "${{ steps.checked.outputs.checked }}",
          };
      assert.deepEqual(job.outputs, expectedOutputs, name);
      assert.equal(
        job.steps.at(-1).run,
        "node harness/ci/merge-gate-verdict.mjs checked",
      );
      assert.equal(job.steps.at(-1).if, undefined);
      if (
        file === "merge-gate.yml" &&
        GATE_APPROVAL_SKIPPED_JOBS.includes(name)
      ) {
        assert.equal(job.if, GATE_MACOS_SCOPE_CONDITION, name);
        assert.deepEqual(job.needs, [GATE_SCOPE_JOB], name);
      } else {
        assert.equal(job.if, undefined, name);
        assert.equal(job.needs, undefined, name);
      }
      const stepNames = job.steps.map((step) => step.name);
      for (const required of PART_STEPS[name])
        assert.equal(
          stepNames.filter((step) => step === required).length,
          1,
          `${name}: ${required}`,
        );
    }
    const verdict = workflow.jobs[aggregate];
    assert.deepEqual(verdict.needs, parts);
    assert.equal(verdict.if, "always()");
    assert.equal(
      verdict.steps[0].with["sparse-checkout"],
      ".github/workflows\nharness/ci\nharness/coverage",
      aggregate,
    );
    assert.equal(
      verdict.steps.some((step) =>
        String(step.uses ?? "").startsWith("actions/setup-node@"),
      ),
      false,
      aggregate,
    );
    const verdictStep = verdict.steps.find((step) => step.name === "verdict");
    assert.equal(
      verdictStep.run,
      `node harness/ci/merge-gate-verdict.mjs verdict ${file} ${aggregate}`,
    );
    assert.deepEqual(verdictStep.env, {
      NEEDS: "${{ toJSON(needs) }}",
    });
    if (aggregate === "linux") {
      const mergeStep = verdict.steps.at(-1);
      assert.equal(mergeStep.name, "coverage merge");
      assert.equal(mergeStep.run, "node harness/ci/coverage-shard.mjs merge");
      assert.deepEqual(mergeStep.env, { NEEDS: "${{ toJSON(needs) }}" });
    }
    assert.deepEqual(expectedParts(workflow, aggregate), [...parts].sort());
    assert.ok(
      WORKFLOWS.find((entry) => entry.file === file).jobs.includes(aggregate),
    );
    for (const name of parts)
      assert.ok(
        WORKFLOWS.find((entry) => entry.file === file).jobs.includes(name),
      );
  }
  assert.deepEqual(ci.jobs.notify.needs, [
    "linux",
    "macos",
    ...MASTER_EXTRA_JOBS,
    "diff-mutants-verdict",
  ]);
});

test("워크플로 정책은 집계 작업이 나눈 작업을 빠뜨리거나 always() 없이 도는 것을 거부한다", () => {
  assert.deepEqual(findings(GATE_PATH, gate), []);
  assert.deepEqual(findings(CI_PATH, ci), []);
  for (const [path, workflow, aggregate, part] of [
    [GATE_PATH, gate, "merge-gate", "merge-gate-hooks-linux-1"],
    [CI_PATH, ci, "linux", "linux-visual"],
  ]) {
    const missing = structuredClone(workflow);
    missing.jobs[aggregate].needs = missing.jobs[aggregate].needs.filter(
      (name) => name !== part,
    );
    assert.ok(
      findings(path, missing).includes(`needs:${aggregate}-verdict`),
      aggregate,
    );
    const conditional = structuredClone(workflow);
    conditional.jobs[aggregate].if = "success()";
    assert.ok(findings(path, conditional).includes(`condition:${aggregate}`));
    const dropped = structuredClone(workflow);
    delete dropped.jobs[aggregate].if;
    assert.ok(findings(path, dropped).includes(`needs:${aggregate}-verdict`));
    const extra = structuredClone(workflow);
    extra.jobs[`${part}-extra`] = structuredClone(workflow.jobs[part]);
    assert.ok(findings(path, extra).includes(`needs:${aggregate}-verdict`));
    const elsewhere = structuredClone(workflow);
    elsewhere.jobs[part].if = "always()";
    assert.ok(findings(path, elsewhere).includes(`condition:${part}`));
  }
});

const ok = { result: "success", outputs: { checked: "yes" } };
const needsOf = (parts, change = {}) =>
  Object.fromEntries(parts.map((name) => [name, change[name] ?? ok]));

test("집계 판정은 모든 나눈 작업이 success이고 완료 출력이 있을 때만 통과한다", () => {
  const parts = ["a", "b", "c"];
  assert.deepEqual(partProblems(needsOf(parts), parts), []);
  const skipped = {
    result: "success",
    outputs: { checked: "yes", heavy: "no" },
  };
  assert.deepEqual(
    partProblems(needsOf(parts, { a: skipped, b: skipped, c: skipped }), parts),
    [],
  );
  for (const result of ["failure", "cancelled", "skipped", "", undefined])
    assert.equal(
      partProblems(needsOf(parts, { b: { ...ok, result } }), parts).length,
      1,
      String(result),
    );
  for (const checked of ["", "no", undefined])
    assert.equal(
      partProblems(
        needsOf(parts, { c: { result: "success", outputs: { checked } } }),
        parts,
      ).length,
      1,
    );
  assert.equal(partProblems(needsOf(parts, { a: skipped }), parts).length, 1);
  assert.equal(partProblems(needsOf(["a", "b"]), parts).length, 3);
  assert.equal(partProblems(needsOf([...parts, "d"]), parts).length, 1);
  assert.equal(partProblems(undefined, parts).length, 1);
  assert.equal(partProblems({}, []).length, 1);
});

test("판정 스크립트는 워크플로 파일의 needs로 기대 작업을 읽고 실패를 종료 코드로 낸다", () => {
  const script = join(repoRoot, "harness/ci/merge-gate-verdict.mjs");
  const run = (args, environment) =>
    spawnSync(process.execPath, [script, ...args], {
      encoding: "utf8",
      env: { PATH: process.env.PATH, ...environment },
    });
  const all = JSON.stringify(needsOf(GATE_NEEDS));
  assert.equal(
    run(["verdict", "merge-gate.yml", "merge-gate"], { NEEDS: all }).status,
    0,
  );
  const approval = {
    result: "success",
    outputs: { checked: "yes", heavy: "no" },
  };
  assert.equal(
    run(["verdict", "merge-gate.yml", "merge-gate"], {
      NEEDS: JSON.stringify(
        Object.fromEntries(
          GATE_NEEDS.map((name) => [
            name,
            GATE_APPROVAL_SKIPPED_JOBS.includes(name)
              ? { result: "skipped", outputs: {} }
              : approval,
          ]),
        ),
      ),
    }).status,
    0,
  );
  for (const macosJob of GATE_APPROVAL_SKIPPED_JOBS) {
    assert.equal(
      run(["verdict", "merge-gate.yml", "merge-gate"], {
        NEEDS: JSON.stringify(
          needsOf(GATE_NEEDS, {
            [macosJob]: { result: "skipped", outputs: {} },
          }),
        ),
      }).status,
      1,
      macosJob,
    );
  }
  assert.equal(
    run(["verdict", "ci.yml", "linux"], {
      NEEDS: JSON.stringify(needsOf(LINUX_PARTS)),
    }).status,
    0,
  );
  assert.equal(run(["verdict", "ci.yml", "linux"], { NEEDS: all }).status, 1);
  assert.equal(run(["verdict", "ci.yml", "macos"], { NEEDS: all }).status, 1);
  assert.equal(
    run(["verdict", "merge-gate.yml", "merge-gate"], {
      NEEDS: JSON.stringify(
        needsOf(GATE_NEEDS, {
          "merge-gate-hooks-linux-1": { result: "cancelled", outputs: {} },
        }),
      ),
    }).status,
    1,
  );
  assert.equal(
    run(["verdict", "merge-gate.yml", "merge-gate"], { NEEDS: "x" }).status,
    1,
  );
  assert.equal(run(["checked"], {}).status, 1);
  assert.equal(run(["verdict"], { NEEDS: all }).status, 1);
});

const cacheSteps = (workflow) =>
  Object.entries(workflow.jobs).flatMap(([name, job]) =>
    job.steps
      .map((step, index) => ({ name, job, step, index }))
      .filter(({ step }) =>
        String(step.uses ?? "").startsWith("actions/cache/"),
      ),
  );

test("빌드 캐시는 master 푸시에서만 저장하고 복원은 출처 확인과 시각 맞춤을 거친다", () => {
  const MASTER =
    "github.event_name == 'push' && github.ref == 'refs/heads/master'";
  assert.deepEqual(
    cacheSteps(gate).filter(({ step }) =>
      step.uses.startsWith("actions/cache/save@"),
    ),
    [],
  );
  for (const workflow of [ci, gate]) {
    for (const { name, job, step, index } of cacheSteps(workflow)) {
      const expectedPaths =
        name === "macos" || name === "merge-gate-macos"
          ? MACOS_CACHE_PATHS
          : CACHE_PATHS;
      assert.equal(step.with.path, expectedPaths.join("\n"), name);
      assert.ok(step.with.key.endsWith("-${{ github.sha }}"), name);
      assert.deepEqual(job.permissions, { contents: "read", actions: "read" });
      if (step.uses.startsWith("actions/cache/save@")) {
        const expectedSaveIf =
          name === "macos" ? MACOS_CACHE_SAVE_CONDITION : MASTER;
        const expectedPruneIf =
          name === "macos" ? MACOS_CACHE_PRUNE_CONDITION : MASTER;
        assert.equal(step.if, expectedSaveIf, name);
        const pruneStep = job.steps[index - 1];
        assert.equal(pruneStep.id, "cache-prune", name);
        assert.equal(pruneStep.run, "node harness/ci/build-cache.mjs prune");
        assert.equal(pruneStep.if, expectedPruneIf);
        assert.match(
          step.with.key,
          /^[a-z0-9-]+-\$\{\{ steps\.cache-prune\.outputs\.[a-z_]+ \}\}-\$\{\{ github\.sha \}\}$/u,
          name,
        );
        if (name === "macos") {
          assert.deepEqual(pruneStep.env, {
            CHECK_OUTCOME: "${{ steps.check.outcome }}",
          });
          assert.ok(
            job.steps.slice(0, index - 1).some((entry) => entry.id === "check"),
          );
        }
      } else {
        assert.match(
          step.with.key,
          /^[a-z0-9-]+-\$\{\{ steps\.cache-guard\.outputs\.[a-z_]+ \}\}-\$\{\{ github\.sha \}\}$/u,
          name,
        );
        assert.equal(
          step.with["restore-keys"],
          step.with.key.replace("${{ github.sha }}", ""),
        );
        const next = job.steps[index + 1];
        const before = job.steps[index - 1];
        assert.equal(before.run, "node harness/ci/build-cache.mjs guard");
        assert.equal(before.id, "cache-guard");
        assert.deepEqual(before.env, { GH_TOKEN: "${{ github.token }}" });
        const allowed = "steps.cache-guard.outputs.allowed == 'yes'";
        assert.equal(
          step.if,
          before.if === undefined ? allowed : `${before.if} && ${allowed}`,
          name,
        );
        assert.equal(next.if, step.if, name);
        assert.ok(
          job.steps
            .slice(0, index - 1)
            .every((entry) => !/^just |cargo /u.test(entry.run ?? "")),
          name,
        );
        assert.equal(next.run, "node harness/ci/build-cache.mjs restore");
        assert.deepEqual(next.env, {
          CACHE_KEY: "${{ steps.cache.outputs.cache-matched-key }}",
          GH_TOKEN: "${{ github.token }}",
        });
        assert.equal(step.id, "cache");
        const names = job.steps.map((entry) => entry.name);
        assert.ok(names.indexOf("fetch") > index, `${name}: fetch`);
        if (names.includes("cargo-mutants"))
          assert.ok(
            names.indexOf("cargo-mutants") > index,
            `${name}: cargo-mutants`,
          );
      }
    }
  }
  const flavorKeySpec = (step) =>
    step.with.key
      .replace("steps.cache-guard.outputs.", "HASH.")
      .replace("steps.cache-prune.outputs.", "HASH.");
  const restoredFlavors = new Set(
    [...cacheSteps(gate), ...cacheSteps(ci)]
      .filter(({ step }) => step.uses.startsWith("actions/cache/restore@"))
      .map(({ step }) => flavorKeySpec(step)),
  );
  const savedFlavors = new Set(
    cacheSteps(ci)
      .filter(({ step }) => step.uses.startsWith("actions/cache/save@"))
      .map(({ step }) => flavorKeySpec(step)),
  );
  assert.deepEqual([...restoredFlavors].sort(), [...savedFlavors].sort());
  const linuxTampered = structuredClone(ci);
  const linuxSaveIndex = linuxTampered.jobs["linux-static"].steps.findIndex(
    (step) => String(step.uses ?? "").startsWith("actions/cache/save@"),
  );
  delete linuxTampered.jobs["linux-static"].steps[linuxSaveIndex - 1].id;
  assert.ok(findings(CI_PATH, linuxTampered).includes("cache:linux-static"));
  for (const mutate of [
    (steps, saveIndex) => {
      steps[saveIndex].if = MASTER;
    },
    (steps, saveIndex) => {
      steps[saveIndex].if = MACOS_CACHE_PRUNE_CONDITION;
    },
    (steps, saveIndex) => {
      steps[saveIndex].if =
        "always() && github.event_name == 'push' && github.ref == 'refs/heads/master' && steps.scope.outputs.heavy != 'no' && steps.cache-prune.outputs.ready == 'yes'";
    },
    (steps, saveIndex) => {
      delete steps[saveIndex - 1].env;
    },
    (steps, saveIndex) => {
      delete steps[saveIndex - 1].id;
    },
    (steps) => {
      const checkStep = steps.find((step) => step.id === "check");
      delete checkStep.id;
    },
  ]) {
    const tampered = structuredClone(ci);
    const saveIndex = tampered.jobs.macos.steps.findIndex((step) =>
      String(step.uses ?? "").startsWith("actions/cache/save@"),
    );
    mutate(tampered.jobs.macos.steps, saveIndex);
    assert.ok(findings(CI_PATH, tampered).includes("cache:macos"));
  }
});

test("캐시 키의 커밋과 바뀐 경로로 옛 시각을 줄 파일과 폴더를 고른다", () => {
  const lock = "c".repeat(64);
  assert.equal(
    commitFromKey(`macos-${lock}-${"a".repeat(40)}`),
    "a".repeat(40),
  );
  assert.equal(
    commitFromKey(`linux-test-${lock}-${"a".repeat(40)}`),
    "a".repeat(40),
  );
  assert.equal(
    commitFromKey(`linux-test-xtask-${lock}-${"a".repeat(40)}`),
    "a".repeat(40),
  );
  assert.equal(commitFromKey(`macos-x-${"a".repeat(40)}`), undefined);
  assert.equal(commitFromKey(`evil-${lock}-${"a".repeat(40)}`), undefined);
  assert.equal(commitFromKey(`macos-${lock}-${"a".repeat(39)}`), undefined);
  assert.equal(commitFromKey(`macos-${lock}-${"A".repeat(40)}`), undefined);
  assert.equal(commitFromKey(`macos-${lock}-`), undefined);
  assert.equal(
    commitFromKey(`evil-macos-${lock}-${"a".repeat(40)}`),
    undefined,
  );
  assert.equal(
    commitFromKey(`x/linux-test-${lock}-${"a".repeat(40)}`),
    undefined,
  );
  assert.equal(commitFromKey(undefined), undefined);
  assert.deepEqual(
    agedPaths(
      ["a/b/c.rs", "a/d.rs", "e/f.rs", "top.toml"],
      ["a/b/c.rs", "g/gone.rs"],
    ),
    { files: ["a/d.rs", "e/f.rs", "top.toml"], directories: ["e"] },
  );
  assert.ok(prunable("incremental", true));
  assert.ok(prunable("S-01", true));
  assert.ok(prunable("mutants.out", true));
  assert.ok(prunable("mutants.out.old", true));
  assert.ok(prunable("test-abc.dSYM", true));
  assert.ok(!prunable("test-abc.dSYM", false));
  assert.ok(!prunable("llvm-cov-target", true));
  assert.ok(prunable("llvm-cov-target", true, { dropLlvmCov: true }));
  assert.ok(prunable("x.profraw", false));
  assert.ok(!prunable("deps", true));
  assert.ok(!prunable("lib.rlib", false));
});

test("build-cache prune은 macOS 후행 검사 실패 시 작업 공간 크레이트를 비우고 외부 의존성 캐시만 저장 가능으로 표시한다", () => {
  const makeTarget = (withDeps = true) => {
    const root = mkdtempSync(join(tmpdir(), "build-cache-prune-"));
    const deps = join(root, "target", "debug", "deps");
    mkdirSync(deps, { recursive: true });
    mkdirSync(join(root, "target", "debug", "incremental"), {
      recursive: true,
    });
    mkdirSync(join(root, "target", "debug", "deps", "bin-123.dSYM"), {
      recursive: true,
    });
    mkdirSync(join(root, "target", "S-01"), { recursive: true });
    mkdirSync(join(root, "target", "mutants.out"), { recursive: true });
    mkdirSync(join(root, "target", "llvm-cov-target", "debug"), {
      recursive: true,
    });
    if (withDeps) writeFileSync(join(deps, "libserde-1234.rlib"), "rlib");
    writeFileSync(join(deps, "sample.profraw"), "prof");
    return root;
  };
  const runPrune = (root, environment, runClean) => {
    const output = join(root, "github-output");
    writeFileSync(output, "");
    const status = prune(
      root,
      { ...environment, GITHUB_OUTPUT: output },
      runClean,
    );
    return { status, output: readFileSync(output, "utf8") };
  };

  const linuxRoot = makeTarget(true);
  assert.equal(prune(linuxRoot, {}), 0);
  assert.equal(existsSync(join(linuxRoot, "target", "llvm-cov-target")), true);
  assert.equal(existsSync(join(linuxRoot, "target", "S-01")), false);
  assert.equal(existsSync(join(linuxRoot, "target", "mutants.out")), false);
  assert.equal(
    existsSync(join(linuxRoot, "target", "debug", "deps", "bin-123.dSYM")),
    false,
  );

  const successRoot = makeTarget(true);
  let cleanCalls = 0;
  const success = runPrune(successRoot, { CHECK_OUTCOME: "success" }, () => {
    cleanCalls += 1;
    return 0;
  });
  assert.deepEqual(success, { status: 0, output: "ready=yes\n" });
  assert.equal(cleanCalls, 0);
  assert.equal(
    existsSync(join(successRoot, "target", "llvm-cov-target")),
    false,
  );
  assert.equal(hasCompiledDependencies(successRoot), true);

  const failureRoot = makeTarget(true);
  const cleaned = [];
  const failure = runPrune(failureRoot, { CHECK_OUTCOME: "failure" }, (cwd) => {
    cleaned.push(cwd);
    return 0;
  });
  assert.deepEqual(failure, { status: 0, output: "ready=yes\n" });
  assert.deepEqual(cleaned, [failureRoot]);
  assert.equal(
    existsSync(join(failureRoot, "target", "llvm-cov-target")),
    false,
  );

  const cleanFailedRoot = makeTarget(true);
  assert.deepEqual(
    runPrune(cleanFailedRoot, { CHECK_OUTCOME: "failure" }, () => 1),
    { status: 0, output: "ready=no\n" },
  );

  const wipedByCleanRoot = makeTarget(true);
  assert.deepEqual(
    runPrune(wipedByCleanRoot, { CHECK_OUTCOME: "failure" }, (cwd) => {
      rmSync(join(cwd, "target", "debug", "deps", "libserde-1234.rlib"));
      return 0;
    }),
    { status: 0, output: "ready=no\n" },
  );

  const noDepsRoot = makeTarget(false);
  let noDepsClean = 0;
  assert.deepEqual(
    runPrune(noDepsRoot, { CHECK_OUTCOME: "failure" }, () => {
      noDepsClean += 1;
      return 0;
    }),
    { status: 0, output: "ready=no\n" },
  );
  assert.equal(noDepsClean, 0);
  assert.equal(hasCompiledDependencies(noDepsRoot), false);

  for (const outcome of ["skipped", "cancelled", ""]) {
    const root = makeTarget(true);
    let called = 0;
    assert.deepEqual(
      runPrune(root, { CHECK_OUTCOME: outcome }, () => {
        called += 1;
        return 0;
      }),
      { status: 0, output: "ready=no\n" },
      outcome,
    );
    assert.equal(called, 0, outcome);
  }
});

const cacheFixture = () => {
  const scratch = mkdtempSync(join(tmpdir(), "build-cache-test-"));
  const root = join(scratch, "repo");
  const home = join(scratch, "home");
  const full = (path) =>
    path.startsWith("~/") ? join(home, path.slice(2)) : join(root, path);
  for (const path of CACHE_PATHS) {
    mkdirSync(join(full(path), ".."), { recursive: true });
    writeFileSync(full(path), "x");
  }
  return { scratch, root, home, full };
};

test("형식이 틀린 키는 목록을 보지 않고 복원한 캐시를 버리고 빈 키는 그대로 둔다", () => {
  for (const key of [
    "macos-x-",
    `macos-x-${"b".repeat(40)}`,
    `evil-${"c".repeat(64)}-${"b".repeat(40)}`,
    `macos-${"c".repeat(64)}-${"b".repeat(40)}-extra`,
  ]) {
    const { root, home, full } = cacheFixture();
    const asked = [];
    const status = restore(root, key, { HOME: home }, (...args) => {
      asked.push(args);
      return { actions_caches: [] };
    });
    assert.equal(status, 0);
    assert.deepEqual(asked, [], key);
    for (const path of CACHE_PATHS) assert.ok(!existsSync(full(path)), key);
  }
  const { root, home, full } = cacheFixture();
  const asked = [];
  restore(root, "", { HOME: home }, (...args) => {
    asked.push(args);
    return undefined;
  });
  assert.deepEqual(asked, []);
  for (const path of CACHE_PATHS) assert.ok(existsSync(full(path)), path);
});

test("복원 전 확인은 master와 이름이 커밋 SHA 앞 12자로 끝나는 merge/** 브랜치에서만 복원을 허용한다", () => {
  const sha = "0123456789ab".padEnd(40, "c");
  const bound = "refs/heads/merge/train-1-0123456789ab";
  const empty = { actions_caches: [] };
  assert.equal(guardProblem(TRUSTED_REF, undefined, undefined), undefined);
  assert.equal(guardProblem(TRUSTED_REF, sha, undefined), undefined);
  assert.equal(guardProblem(bound, sha, empty), undefined);
  assert.equal(
    guardProblem(bound, sha, { actions_caches: [{ ref: TRUSTED_REF }] }),
    undefined,
  );
  for (const ref of [
    "refs/pull/1/merge",
    "refs/heads/merge/train-1",
    "refs/heads/merge/approve-H-99",
    "refs/heads/merge/train-1-0123456789aa",
    "refs/heads/merge/train-1-0123456789a",
    "refs/heads/merge/-0123456789ab",
    "refs/heads/merge/0123456789ab",
    "refs/heads/feature-0123456789ab",
    "refs/heads/merge/x-0123456789ab/y",
    "refs/tags/merge/train-1-0123456789ab",
    "",
    undefined,
  ])
    assert.ok(guardProblem(ref, sha, empty), String(ref));
  for (const value of [undefined, "", "0123456789ab", sha.toUpperCase()])
    assert.ok(guardProblem(bound, value, empty), String(value));
  assert.ok(guardProblem(bound, sha, { actions_caches: [{ ref: bound }] }));
  assert.ok(guardProblem(bound, sha, undefined));
  assert.ok(guardProblem(bound, sha, {}));
  const { scratch } = cacheFixture();
  const run = (ref, listing, commit = sha) => {
    const output = join(scratch, `output-${Math.random()}`);
    const asked = [];
    const printed = [];
    const write = process.stdout.write;
    process.stdout.write = (text) => printed.push(String(text));
    try {
      guard(
        {
          GITHUB_REF: ref,
          GITHUB_SHA: commit,
          GITHUB_REPOSITORY: "o/r",
          GITHUB_OUTPUT: output,
        },
        (...args) => {
          asked.push(args);
          return listing;
        },
      );
    } finally {
      process.stdout.write = write;
    }
    return { written: readFileSync(output, "utf8"), asked, printed };
  };
  const parseOutputs = (text) =>
    Object.fromEntries(
      text
        .trim()
        .split("\n")
        .filter((line) => line !== "")
        .map((line) => line.split("=")),
    );
  const expectedHashes = lockHashes(repoRoot);
  const allowed = run(bound, empty);
  assert.deepEqual(parseOutputs(allowed.written), {
    allowed: "yes",
    ...expectedHashes,
  });
  assert.deepEqual(allowed.asked, [["o/r", `ref=${bound}`]]);
  assert.equal(
    parseOutputs(
      run(bound, { actions_caches: [{ ref: bound, key: "x" }] }).written,
    ).allowed,
    "no",
  );
  assert.equal(parseOutputs(run(bound, undefined).written).allowed, "no");
  for (const ref of ["refs/pull/1/merge", "refs/heads/merge/train-1"]) {
    const refused = run(ref, empty);
    assert.deepEqual(
      [parseOutputs(refused.written).allowed, refused.asked],
      ["no", []],
    );
    assert.match(refused.printed.join(""), /캐시 없이 돈다/u);
  }
  const trusted = run(TRUSTED_REF, undefined);
  assert.deepEqual(
    [parseOutputs(trusted.written), trusted.asked],
    [{ allowed: "yes", ...expectedHashes }, []],
  );
});

test("build-cache lock 해시는 워크스페이스 버전 범프에서 유지되고 외부 의존성·비워크스페이스 path·프로파일·툴체인·컴파일 플래그·스키마 변경에서 달라진다", () => {
  const realLock = readFileSync(join(repoRoot, "Cargo.lock"), "utf8");
  const realCargoToml = readFileSync(join(repoRoot, "Cargo.toml"), "utf8");
  const workspaceMembers = readWorkspaceMemberNames(repoRoot);
  assert.ok(workspaceMembers.has("domain"));
  assert.ok(workspaceMembers.has("application"));
  assert.ok(workspaceMembers.has("src-tauri"));
  assert.ok(workspaceMembers.has("xtask"));
  const realToolchain = readFileSync(
    join(repoRoot, "rust-toolchain.toml"),
    "utf8",
  );
  const realTools = readFileSync(
    join(repoRoot, "harness/ci/tools.json"),
    "utf8",
  );
  const realJustfile = readFileSync(join(repoRoot, "justfile"), "utf8");
  const realCoverage = readFileSync(
    join(repoRoot, "crates/xtask/src/coverage_check.rs"),
    "utf8",
  );
  const currentVersion = /^version = "([^"]+)"$/mu.exec(realCargoToml)[1];
  const bumpedLock = realLock
    .split(/(?=^\[\[package\]\]$)/mu)
    .map((block) =>
      !block.includes("\nsource = ") && !block.includes("\nchecksum = ")
        ? block.replace(
            `version = "${currentVersion}"`,
            'version = "9.9.9-release-test"',
          )
        : block,
    )
    .join("");
  assert.notEqual(bumpedLock, realLock);
  assert.equal(
    normalizeCargoLock(bumpedLock, workspaceMembers),
    normalizeCargoLock(realLock, workspaceMembers),
  );

  const baseInput = {
    lockText: realLock,
    workspaceMembers,
    toolchainText: realToolchain,
    toolsText: realTools,
    profileConfig: extractCargoProfileConfig(realCargoToml),
    compileFlags: extractJustfileCompileFlags(realJustfile, "coverage-check"),
    extra: extractCoverageProfileFlags(realCoverage),
  };
  const baseHash = computeLockHash(baseInput);
  assert.match(baseHash, /^[0-9a-f]{64}$/u);
  assert.equal(
    computeLockHash({ ...baseInput, lockText: bumpedLock }),
    baseHash,
  );

  const sampleLock = [
    "version = 4",
    "",
    "[[package]]",
    'name = "domain"',
    'version = "0.5.31"',
    "dependencies = [",
    ' "rust_decimal",',
    "]",
    "",
    "[[package]]",
    'name = "application"',
    'version = "0.5.31"',
    "dependencies = [",
    ' "domain 0.5.31",',
    ' "serde",',
    "]",
    "",
    "[[package]]",
    'name = "rust_decimal"',
    'version = "1.43.0"',
    'source = "registry+https://github.com/rust-lang/crates.io-index"',
    'checksum = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"',
    "",
    "[[package]]",
    'name = "serde"',
    'version = "1.0.230"',
    'source = "registry+https://github.com/rust-lang/crates.io-index"',
    'checksum = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"',
    "",
  ].join("\n");
  const sampleMembers = new Set(["domain", "application"]);
  const sampleBumped = sampleLock.replaceAll("0.5.31", "0.5.32");
  const sampleBase = computeLockHash({
    ...baseInput,
    workspaceMembers: sampleMembers,
    lockText: sampleLock,
  });
  assert.equal(
    computeLockHash({
      ...baseInput,
      workspaceMembers: sampleMembers,
      lockText: sampleBumped,
    }),
    sampleBase,
  );

  const vendorPathLock = `${sampleLock}\n[[package]]\nname = "vendor-helper"\nversion = "0.1.0"\n`;
  const vendorPathBumped = vendorPathLock.replace(
    'version = "0.1.0"',
    'version = "0.1.1"',
  );
  assert.notEqual(
    computeLockHash({
      ...baseInput,
      workspaceMembers: sampleMembers,
      lockText: vendorPathBumped,
    }),
    computeLockHash({
      ...baseInput,
      workspaceMembers: sampleMembers,
      lockText: vendorPathLock,
    }),
    "non-workspace path dependency bump must invalidate lock hash",
  );

  const trailingPatchLock = [
    "version = 4",
    "",
    "[[package]]",
    'name = "domain"',
    'version = "0.5.31"',
    "",
    "[[patch.unused]]",
    'name = "unused-crate"',
    'version = "1.0.0"',
    'source = "registry+https://github.com/rust-lang/crates.io-index"',
    "",
    "[metadata]",
    'source = "kept"',
    "",
  ].join("\n");
  const trailingPatchBumped = trailingPatchLock.replace(
    'version = "0.5.31"',
    'version = "0.5.32"',
  );
  assert.equal(
    normalizeCargoLock(trailingPatchBumped, sampleMembers),
    normalizeCargoLock(trailingPatchLock, sampleMembers),
  );
  assert.equal(
    computeLockHash({
      ...baseInput,
      workspaceMembers: sampleMembers,
      lockText: trailingPatchBumped,
    }),
    computeLockHash({
      ...baseInput,
      workspaceMembers: sampleMembers,
      lockText: trailingPatchLock,
    }),
  );
  assert.notEqual(
    computeLockHash({
      ...baseInput,
      workspaceMembers: sampleMembers,
      lockText: trailingPatchLock.replace(
        'version = "1.0.0"',
        'version = "1.0.1"',
      ),
    }),
    computeLockHash({
      ...baseInput,
      workspaceMembers: sampleMembers,
      lockText: trailingPatchLock,
    }),
  );

  const mutatingCases = [
    [
      "external dep added",
      {
        lockText: `${sampleLock}\n[[package]]\nname = "extra"\nversion = "1.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"\n`,
      },
    ],
    [
      "external dep removed",
      {
        lockText: sampleLock.split('[[package]]\nname = "serde"')[0],
      },
    ],
    [
      "external dep version changed",
      {
        lockText: sampleLock.replace(
          'version = "1.0.230"',
          'version = "1.0.231"',
        ),
      },
    ],
    [
      "external dep checksum changed",
      {
        lockText: sampleLock.replace(
          "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
          "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
        ),
      },
    ],
    [
      "external dep source changed",
      {
        lockText: sampleLock.replace(
          'source = "registry+https://github.com/rust-lang/crates.io-index"',
          'source = "git+https://example.invalid/repo#abc"',
        ),
      },
    ],
    [
      "workspace dependency edge changed",
      {
        lockText: sampleLock.replace(
          ' "rust_decimal",',
          ' "rust_decimal",\n "serde",',
        ),
      },
    ],
    [
      "rust-toolchain changed",
      { toolchainText: `${realToolchain}# changed\n` },
    ],
    ["tools.json changed", { toolsText: `${realTools}\n` }],
    [
      "RUSTFLAGS / compileFlags changed",
      { compileFlags: `${baseInput.compileFlags}\nRUSTFLAGS=-C debuginfo=2` },
    ],
    [
      "coverage external opt changed",
      {
        extra: extractCoverageProfileFlags(
          realCoverage.replace("opt-level=1", "opt-level=2"),
        ),
      },
    ],
    [
      "cache schema version changed",
      { schemaVersion: `${CACHE_SCHEMA_VERSION}-next` },
    ],
    ["cache paths changed", { paths: [...CACHE_PATHS, "extra-dir"] }],
  ];
  for (const [label, override] of mutatingCases) {
    assert.notEqual(
      computeLockHash({
        ...baseInput,
        workspaceMembers: sampleMembers,
        lockText: sampleLock,
        ...override,
      }),
      sampleBase,
      label,
    );
  }

  assert.throws(() => extractCoverageProfileFlags(""));
  assert.throws(() =>
    extractCoverageProfileFlags(
      'pub(crate) const COVERAGE_OPTIMIZED_EXTERNAL_PACKAGES: [&str; 1] = ["time"];',
    ),
  );
  assert.throws(() =>
    extractCoverageProfileFlags(
      'let flag = "profile.dev.package.time.opt-level=1";',
    ),
  );
  assert.throws(() => extractLinuxTestProfileFlags(""));
  assert.throws(() => extractMacosProfileFlags(""));
  assert.ok(
    MACOS_OPTIMIZED_EXTERNAL_PACKAGES.includes("libsqlite3-sys") &&
      MACOS_OPTIMIZED_EXTERNAL_PACKAGES.includes("rusqlite"),
  );
  assert.ok(
    macosCargoConfigArgs().includes(
      "profile.dev.package.libsqlite3-sys.opt-level=2",
    ),
  );
  assert.equal(
    macosCargoConfigArgs().some((arg) => arg.includes("profile.test.")),
    false,
  );
  assert.throws(() =>
    extractJustfileCompileFlags(realJustfile, "missing-recipe"),
  );
  assert.throws(() =>
    extractJustfileCompileFlags(realJustfile, [
      "linux-clippy-check",
      "missing-recipe",
    ]),
  );
  assert.equal(
    extractJustfileCompileFlags(
      "[env('RUSTFLAGS', '-C debuginfo=1')]\ncheck:\n  echo ok\n",
      "check",
    ),
    extractJustfileCompileFlags(
      '[env("RUSTFLAGS", "-C debuginfo=1")]\ncheck:\n  echo ok\n',
      "check",
    ),
  );
  assert.equal(
    extractJustfileCompileFlags(
      "[private, env('CARGO_PROFILE_DEV_OPT_LEVEL', '2')]\ncheck:\n  echo ok\n",
      "check",
    ),
    "check:CARGO_PROFILE_DEV_OPT_LEVEL=2",
  );

  const hashes = lockHashes(repoRoot);
  assert.deepEqual(Object.keys(hashes).sort(), [
    "hash",
    "linux_coverage_hash",
    "linux_test_hash",
    "linux_test_xtask_hash",
    "macos_hash",
  ]);
  for (const [name, value] of Object.entries(hashes)) {
    assert.match(value, /^[0-9a-f]{64}$/u, name);
  }
  assert.notEqual(hashes.hash, hashes.linux_test_hash);
  assert.notEqual(hashes.hash, hashes.linux_test_xtask_hash);
  assert.notEqual(hashes.hash, hashes.linux_coverage_hash);
  assert.notEqual(hashes.hash, hashes.macos_hash);
  assert.notEqual(
    lockHashes(repoRoot, { RUSTFLAGS: "-C target-cpu=native" }).hash,
    hashes.hash,
  );
  assert.notEqual(
    lockHashes(repoRoot, { CARGO_PROFILE_DEV_DEBUG: "true" }).hash,
    hashes.hash,
  );
  assert.notEqual(
    lockHashes(repoRoot, { CARGO_PROFILE_TEST_OPT_LEVEL: "2" }).linux_test_hash,
    hashes.linux_test_hash,
  );
  assert.equal(
    extractProfileEnvFlags({
      RUSTFLAGS: "-C debuginfo=1",
      CARGO_PROFILE_DEV_LTO: "off",
      IGNORED: "1",
    }),
    extractProfileEnvFlags({
      CARGO_PROFILE_DEV_LTO: "off",
      RUSTFLAGS: "-C debuginfo=1",
    }),
  );
  assert.ok(extractCoverageProfileFlags(realCoverage).includes("rust_decimal"));
  assert.ok(extractCoverageProfileFlags(realCoverage).includes("opt-level=1"));

  const tempRepo = mkdtempSync(join(tmpdir(), "build-cache-lock-root-"));
  try {
    const copyRepoFile = (relPath) => {
      const dest = join(tempRepo, relPath);
      mkdirSync(join(dest, ".."), { recursive: true });
      writeFileSync(dest, readFileSync(join(repoRoot, relPath), "utf8"));
    };
    for (const relPath of [
      "Cargo.toml",
      "Cargo.lock",
      "rust-toolchain.toml",
      "justfile",
      "harness/ci/tools.json",
      "harness/ci/slow-tests.mjs",
      "harness/ci/linux/exclusions.json",
      "harness/ci/linux/exclusions.mjs",
      "crates/xtask/src/coverage_check.rs",
    ]) {
      copyRepoFile(relPath);
    }
    const membersMatch = /members\s*=\s*\[([\s\S]*?)\]/u.exec(realCargoToml);
    for (const match of membersMatch[1].matchAll(/"([^"]+)"/gu)) {
      copyRepoFile(join(match[1], "Cargo.toml"));
    }
    assert.deepEqual(lockHashes(tempRepo), hashes);

    writeFileSync(
      join(tempRepo, "Cargo.toml"),
      `${realCargoToml}\n[profile.dev]\nopt-level = 1\n`,
    );
    const profileChanged = lockHashes(tempRepo);
    for (const key of Object.keys(hashes)) {
      assert.notEqual(
        profileChanged[key],
        hashes[key],
        `Cargo.toml profile ${key}`,
      );
    }
    writeFileSync(join(tempRepo, "Cargo.toml"), realCargoToml);

    writeFileSync(
      join(tempRepo, "Cargo.toml"),
      realCargoToml.replace("members = [", "default-members = []\nmembers = ["),
    );
    assert.deepEqual(readWorkspaceMemberNames(tempRepo), workspaceMembers);
    writeFileSync(
      join(tempRepo, "Cargo.toml"),
      realCargoToml.replace(
        "members = [",
        'default-members = ["crates/domain"]\nmembers = [',
      ),
    );
    assert.deepEqual(readWorkspaceMemberNames(tempRepo), workspaceMembers);
    writeFileSync(
      join(tempRepo, "Cargo.toml"),
      realCargoToml.replace(
        "members = [",
        '# members = ["crates/nonexistent"]\nmembers = [',
      ),
    );
    assert.deepEqual(readWorkspaceMemberNames(tempRepo), workspaceMembers);
    writeFileSync(join(tempRepo, "Cargo.toml"), realCargoToml);

    writeFileSync(
      join(tempRepo, "justfile"),
      realJustfile.replace(
        "linux-clippy-check: check-node",
        '[env("CARGO_PROFILE_DEV_OPT_LEVEL", "2")]\nlinux-clippy-check: check-node',
      ),
    );
    assert.notEqual(lockHashes(tempRepo).hash, hashes.hash);
    writeFileSync(
      join(tempRepo, "justfile"),
      realJustfile.replace(
        "linux-clippy-check: check-node",
        "[env('CARGO_PROFILE_DEV_OPT_LEVEL', '2')]\nlinux-clippy-check: check-node",
      ),
    );
    assert.notEqual(lockHashes(tempRepo).hash, hashes.hash);
    writeFileSync(
      join(tempRepo, "justfile"),
      realJustfile.replace(
        "linux-clippy-check: check-node",
        '[private, env("CARGO_PROFILE_DEV_OPT_LEVEL", "2")]\nlinux-clippy-check: check-node',
      ),
    );
    assert.notEqual(lockHashes(tempRepo).hash, hashes.hash);
    writeFileSync(
      join(tempRepo, "justfile"),
      realJustfile.replace(
        "linux-clippy-check: check-node",
        "[private, env('CARGO_PROFILE_DEV_OPT_LEVEL', '2')]\nlinux-clippy-check: check-node",
      ),
    );
    assert.notEqual(lockHashes(tempRepo).hash, hashes.hash);
    writeFileSync(
      join(tempRepo, "justfile"),
      realJustfile.replace(
        "linux-arch-check: check-node",
        '[env("CARGO_PROFILE_DEV_OPT_LEVEL", "2")]\nlinux-arch-check: check-node',
      ),
    );
    assert.notEqual(lockHashes(tempRepo).hash, hashes.hash);
    writeFileSync(join(tempRepo, "justfile"), realJustfile);

    const realSlowTests = readFileSync(
      join(repoRoot, "harness/ci/slow-tests.mjs"),
      "utf8",
    );
    writeFileSync(
      join(tempRepo, "harness/ci/slow-tests.mjs"),
      realSlowTests.replace(
        '["domain", "rust_decimal", "time"]',
        '["domain", "rust_decimal", "time", "serde"]',
      ),
    );
    assert.notEqual(
      lockHashes(tempRepo).linux_test_hash,
      hashes.linux_test_hash,
    );
    writeFileSync(join(tempRepo, "harness/ci/slow-tests.mjs"), realSlowTests);

    rmSync(join(tempRepo, "crates/xtask/src/coverage_check.rs"));
    assert.throws(() => lockHashes(tempRepo));
  } finally {
    rmSync(tempRepo, { recursive: true, force: true });
  }

  const pruneTarget = mkdtempSync(join(tmpdir(), "build-cache-prune-hashes-"));
  try {
    const outFile = join(pruneTarget, "github-output");
    writeFileSync(outFile, "");
    assert.equal(
      prune(pruneTarget, { GITHUB_OUTPUT: outFile }, undefined, repoRoot),
      0,
    );
    const parsed = Object.fromEntries(
      readFileSync(outFile, "utf8")
        .trim()
        .split("\n")
        .filter((line) => line !== "")
        .map((line) => line.split("=")),
    );
    assert.deepEqual(parsed, hashes);
  } finally {
    rmSync(pruneTarget, { recursive: true, force: true });
  }
});

test("캐시 목록은 마지막 쪽까지 모두 읽고 한 쪽이라도 못 읽으면 읽지 못한 것으로 본다", () => {
  const full = Array.from({ length: 100 }, (_, index) => ({ id: index }));
  const pages = [full, full, [{ id: "last" }]];
  const read = [];
  const listing = allPages((page) => {
    read.push(page);
    return pages[page - 1];
  });
  assert.deepEqual(read, [1, 2, 3]);
  assert.equal(listing.actions_caches.length, 201);
  assert.deepEqual(
    allPages((page) => (page === 1 ? full : undefined)),
    undefined,
  );
  assert.deepEqual(
    allPages(() => []),
    { actions_caches: [] },
  );
});

test("master 밖에서 만든 같은 키가 있거나 목록을 못 읽으면 복원한 캐시를 버린다", () => {
  const key = `macos-${"c".repeat(64)}-${"b".repeat(40)}`;
  const entry = (ref) => ({ key, ref });
  assert.equal(
    provenanceProblem(key, { actions_caches: [entry(TRUSTED_REF)] }),
    undefined,
  );
  assert.ok(
    provenanceProblem(key, {
      actions_caches: [entry(TRUSTED_REF), entry("refs/heads/merge/x")],
    }),
  );
  assert.ok(provenanceProblem(key, { actions_caches: [] }));
  assert.ok(
    provenanceProblem(key, {
      actions_caches: [{ key: `${key}0`, ref: TRUSTED_REF }],
    }),
  );
  assert.ok(provenanceProblem(key, undefined));
  const scratch = mkdtempSync(join(tmpdir(), "build-cache-test-"));
  const root = join(scratch, "repo");
  const home = join(scratch, "home");
  for (const path of CACHE_PATHS) {
    const full = path.startsWith("~/")
      ? join(home, path.slice(2))
      : join(root, path);
    mkdirSync(join(full, ".."), { recursive: true });
    writeFileSync(full, "x");
  }
  const kept = join(home, ".cargo", "bin", "cargo-nextest");
  writeFileSync(kept, "x");
  const status = restore(
    root,
    key,
    { HOME: home, GITHUB_REPOSITORY: "o/r" },
    () => ({
      actions_caches: [entry("refs/pull/1/merge")],
    }),
  );
  assert.equal(status, 0);
  for (const path of CACHE_PATHS) {
    const full = path.startsWith("~/")
      ? join(home, path.slice(2))
      : join(root, path);
    assert.ok(!existsSync(full), path);
  }
  assert.ok(existsSync(kept));
});

test("앱·훅 테스트는 macOS·화면 감사·플랫폼 중립으로 겹치지 않게 나뉘고 macOS 전용 의존 테스트는 macOS에 남는다", () => {
  const macosListed = readMacosAppTests(repoRoot);
  const macosRustListed = readMacosRustAppTests(repoRoot);
  const screenListed = readScreenAuditTests(repoRoot);
  const screenWeights = readScreenAuditWeights(repoRoot);
  assert.deepEqual(Object.keys(screenWeights).sort(), screenListed);
  for (const file of screenListed) {
    assert.ok(
      Number.isInteger(screenWeights[file]) && screenWeights[file] > 0,
      file,
    );
  }
  const screenShard1 = shardFiles(screenListed, "1/2", screenWeights);
  const screenShard2 = shardFiles(screenListed, "2/2", screenWeights);
  assert.deepEqual([...screenShard1, ...screenShard2].sort(), screenListed);
  assert.deepEqual(
    screenShard1.filter((file) => screenShard2.includes(file)),
    [],
  );
  assert.deepEqual(
    shardFiles(screenListed, "1/2", screenWeights),
    screenShard1,
  );
  assert.deepEqual(
    shardFiles(screenListed, "2/2", screenWeights),
    screenShard2,
  );
  const shardOf = (file) => (screenShard1.includes(file) ? 1 : 2);
  assert.notEqual(
    shardOf("apps/desktop/tests/screen-window-fill.test.mjs"),
    shardOf("apps/desktop/tests/chat-panel-overlap.test.mjs"),
  );
  assert.notEqual(
    shardOf("apps/desktop/tests/dock-float-insert.test.mjs"),
    shardOf("apps/desktop/tests/chat-panel-overlap.test.mjs"),
  );
  const screenWeightSum = (list) =>
    list.reduce((total, file) => total + screenWeights[file], 0);
  assert.ok(
    Math.abs(screenWeightSum(screenShard1) - screenWeightSum(screenShard2)) <=
      20,
  );
  const weightedArgs = nodeArguments(
    { groups: {}, node: [], nextest: [] },
    { kind: "gate", changed: [] },
    "apps/desktop/tests/*.test.mjs",
    "1/2",
    screenListed,
    screenWeights,
  ).args;
  assert.deepEqual(weightedArgs, ["--test", ...screenShard1]);
  assert.equal(
    weightedArgs.some((arg) => arg.startsWith("--test-shard=")),
    false,
  );
  const withUnlisted = [...screenListed, "apps/desktop/tests/extra.test.mjs"];
  assert.deepEqual(
    [
      ...shardFiles(withUnlisted, "1/2", screenWeights),
      ...shardFiles(withUnlisted, "2/2", screenWeights),
    ].sort(),
    [...withUnlisted].sort(),
  );
  for (const malformedWeights of [null, [], "bad", 42]) {
    assert.deepEqual(
      [
        ...shardFiles(screenListed, "1/2", malformedWeights),
        ...shardFiles(screenListed, "2/2", malformedWeights),
      ].sort(),
      screenListed,
      JSON.stringify(malformedWeights),
    );
    assert.deepEqual(
      nodeArguments(
        { groups: {}, node: [], nextest: [] },
        { kind: "gate", changed: [] },
        "apps/desktop/tests/*.test.mjs",
        "1/2",
        screenListed,
        malformedWeights,
      ).args,
      ["--test", ...shardFiles(screenListed, "1/2", {})],
      JSON.stringify(malformedWeights),
    );
  }
  assert.deepEqual(
    shardFiles(["b.test.mjs", "A.test.mjs", "a.test.mjs"], "1/2", {
      "b.test.mjs": 10,
      "A.test.mjs": 10,
      "a.test.mjs": 10,
    }),
    ["A.test.mjs", "b.test.mjs"],
  );
  const all = readdirSync(join(repoRoot, "apps/desktop/tests"))
    .filter((name) => name.endsWith(".test.mjs"))
    .map((name) => `apps/desktop/tests/${name}`)
    .sort();
  assert.deepEqual(
    macosListed,
    [...new Set(macosListed)].sort(),
    MACOS_APP_TESTS_FILE,
  );
  assert.deepEqual(
    macosRustListed,
    [...new Set(macosRustListed)].sort(),
    MACOS_RUST_APP_TESTS_FILE,
  );
  assert.deepEqual(
    screenListed,
    [...new Set(screenListed)].sort(),
    SCREEN_AUDIT_TESTS_FILE,
  );
  for (const file of [...macosListed, ...macosRustListed, ...screenListed])
    assert.ok(all.includes(file), file);
  const macos = platformFiles(
    all,
    macosListed,
    MACOS_ONLY,
    screenListed,
    macosRustListed,
  );
  const macosRust = platformFiles(
    all,
    macosListed,
    MACOS_RUST_APP,
    screenListed,
    macosRustListed,
  );
  const screen = platformFiles(
    all,
    macosListed,
    SCREEN_AUDIT,
    screenListed,
    macosRustListed,
  );
  const neutral = platformFiles(
    all,
    macosListed,
    PLATFORM_NEUTRAL,
    screenListed,
    macosRustListed,
  );
  const appLinuxWeights = readAppLinuxWeights(repoRoot);
  const appLinuxWeightKeys = Object.keys(appLinuxWeights);
  assert.deepEqual(
    appLinuxWeightKeys,
    [...appLinuxWeightKeys].sort(),
    APP_LINUX_WEIGHTS_FILE,
  );
  for (const file of appLinuxWeightKeys) {
    assert.ok(neutral.includes(file), file);
    assert.ok(
      Number.isInteger(appLinuxWeights[file]) && appLinuxWeights[file] > 0,
      file,
    );
  }
  const appShard1 = shardFiles(neutral, "1/2", appLinuxWeights);
  const appShard2 = shardFiles(neutral, "2/2", appLinuxWeights);
  assert.deepEqual([...appShard1, ...appShard2].sort(), neutral);
  assert.deepEqual(
    appShard1.filter((file) => appShard2.includes(file)),
    [],
  );
  const appWeightSum = (list) =>
    list.reduce(
      (total, file) => total + (appLinuxWeights[file] ?? DEFAULT_SHARD_WEIGHT),
      0,
    );
  assert.ok(Math.abs(appWeightSum(appShard1) - appWeightSum(appShard2)) <= 20);
  assert.notEqual(
    appShard1.includes("apps/desktop/tests/boundaries.test.mjs"),
    appShard1.includes("apps/desktop/tests/o12-approval-guide.test.mjs"),
  );
  const neutralWithExtra = [...neutral, "apps/desktop/tests/extra.test.mjs"];
  assert.deepEqual(
    [
      ...shardFiles(neutralWithExtra, "1/2", appLinuxWeights),
      ...shardFiles(neutralWithExtra, "2/2", appLinuxWeights),
    ].sort(),
    [...neutralWithExtra].sort(),
  );
  const appWeightedArgs = nodeArguments(
    { groups: {}, node: [], nextest: [] },
    { kind: "gate", changed: [] },
    "apps/desktop/tests/*.test.mjs",
    "1/2",
    neutral,
    appLinuxWeights,
  ).args;
  assert.deepEqual(appWeightedArgs, ["--test", ...appShard1]);
  assert.equal(
    appWeightedArgs.some((arg) => arg.startsWith("--test-shard=")),
    false,
  );
  assert.deepEqual(macos, macosListed);
  assert.deepEqual(macosRust, macosRustListed);
  assert.deepEqual(screen, screenListed);
  assert.deepEqual([...macos, ...macosRust, ...screen, ...neutral].sort(), all);
  assert.equal(
    macosRust.some((file) => macos.includes(file) || screen.includes(file)),
    false,
  );
  assert.equal(
    screen.some((file) => macos.includes(file)),
    false,
  );
  assert.equal(
    neutral.some(
      (file) =>
        macos.includes(file) ||
        macosRust.includes(file) ||
        screen.includes(file),
    ),
    false,
  );
  for (const file of all) {
    const source = readFileSync(join(repoRoot, file), "utf8");
    if (source.includes("harness/screen-audit/")) {
      assert.ok(
        macosListed.includes(file) || screenListed.includes(file),
        file,
      );
    }
    if (source.includes("WKWebView")) {
      assert.ok(macosListed.includes(file), file);
    }
  }
  const hookListed = readMacosHookTests(repoRoot);
  const allHooks = readdirSync(join(repoRoot, "harness/claude-hooks/tests"))
    .filter((name) => name.endsWith(".test.mjs"))
    .map((name) => `harness/claude-hooks/tests/${name}`)
    .sort();
  assert.deepEqual(
    hookListed,
    [...new Set(hookListed)].sort(),
    MACOS_HOOK_TESTS_FILE,
  );
  for (const file of hookListed) assert.ok(allHooks.includes(file), file);
  const macosHooks = platformFiles(allHooks, hookListed, MACOS_HOOKS);
  const linuxHooks = platformFiles(allHooks, hookListed, LINUX_HOOKS);
  assert.deepEqual(macosHooks, hookListed);
  assert.deepEqual([...macosHooks, ...linuxHooks].sort(), allHooks);
  assert.equal(
    linuxHooks.some((file) => macosHooks.includes(file)),
    false,
  );
  for (const file of allHooks) {
    if (readFileSync(join(repoRoot, file), "utf8").includes("sandbox-exec")) {
      assert.ok(hookListed.includes(file), file);
    }
  }
});

test("build-cache prune은 모든 환경에서 incremental을 지우고 macOS 성공 시에만 오래된 작업 공간 산출물을 정리한다", () => {
  assert.equal(prunable("cargo-timings", true), true);
  assert.equal(prunable("incremental", true), true);

  const seed = () => {
    const root = mkdtempSync(join(tmpdir(), "build-cache-prune-"));
    const deps = join(root, "target", "debug", "deps");
    const incr = join(root, "target", "debug", "incremental");
    mkdirSync(deps, { recursive: true });
    writeFileSync(join(deps, "libserde-1234567890abcdef.rlib"), "rlib");
    mkdirSync(join(root, "target", "cargo-timings"), { recursive: true });
    mkdirSync(join(incr, "src_tauri-abc123", "s-new00002-222222-hashnew"), {
      recursive: true,
    });
    for (let index = 0; index < 8; index += 1) {
      const file = join(deps, `libsrc_tauri-111111111111110${index}.rlib`);
      writeFileSync(file, "cur");
      const when = new Date(`2026-01-02T12:0${index}:00Z`);
      utimesSync(file, when, when);
    }
    const stale = join(deps, "libsrc_tauri-0000000000000001.rlib");
    writeFileSync(stale, "old");
    const oldWhen = new Date("2026-01-02T11:00:00Z");
    utimesSync(stale, oldWhen, oldWhen);
    return { root, deps, incr, stale };
  };

  const successCase = seed();
  try {
    assert.equal(
      prune(successCase.root, { CHECK_OUTCOME: "success" }, () => 0, repoRoot),
      0,
    );
    assert.equal(
      existsSync(join(successCase.root, "target", "cargo-timings")),
      false,
    );
    assert.equal(existsSync(successCase.incr), false);
    assert.equal(existsSync(successCase.stale), false);
    assert.equal(
      existsSync(join(successCase.deps, "libserde-1234567890abcdef.rlib")),
      true,
    );
  } finally {
    rmSync(successCase.root, { recursive: true, force: true });
  }

  const failureCase = seed();
  try {
    assert.equal(
      prune(failureCase.root, { CHECK_OUTCOME: "failure" }, () => 0),
      0,
    );
    assert.equal(existsSync(failureCase.incr), false);
  } finally {
    rmSync(failureCase.root, { recursive: true, force: true });
  }

  const linuxCase = seed();
  try {
    assert.equal(prune(linuxCase.root, {}), 0);
    assert.equal(existsSync(linuxCase.incr), false);
    assert.equal(existsSync(linuxCase.stale), true);
  } finally {
    rmSync(linuxCase.root, { recursive: true, force: true });
  }

  assert.equal(
    pruneStaleWorkspaceDeps(
      join(tmpdir(), "nonexistent-deps-dir"),
      new Set(["src-tauri"]),
    ),
    0,
  );
});

test("gate-macos-tail은 후행 검사 7개를 3개 병렬 레인으로 나누고 한 레인이 실패해도 다른 레인 종료를 기다린 뒤 실패 코드를 반환한다", async () => {
  assert.equal(MACOS_TAIL_LANES.length, 3);
  const commands = macosTailCommands();
  assert.equal(commands.length, 7);
  assert.equal(new Set(commands).size, 7);

  const started = [];
  const finished = [];
  const okCode = await runMacosTail(
    "/tmp/repo",
    "/usr/local/bin/just",
    "HEAD",
    async (command, args) => {
      started.push(`${command} ${args.join(" ")}`);
      await new Promise((resolve) => setTimeout(resolve, 10));
      finished.push(`${command} ${args.join(" ")}`);
      return { status: 0, stdout: "", stderr: "", durationMs: 10 };
    },
  );
  assert.equal(okCode, 0);
  assert.equal(started.length, 7);
  assert.equal(finished.length, 7);

  let siblingCompleted = false;
  let flushedBeforeSibling = false;
  const failStdout = [];
  const failStderr = [];
  const failCode = await runMacosTail(
    "/tmp/repo",
    "/usr/local/bin/just",
    "HEAD",
    async (command, args) => {
      const key = `${command} ${args.join(" ")}`;
      if (key.includes("sqlcipher")) {
        return {
          status: 1,
          stdout: "sqlcipher-out\n",
          stderr: "boom\n",
          durationMs: 5,
        };
      }
      if (key.includes("--macos-only")) {
        await new Promise((resolve) => setTimeout(resolve, 40));
        flushedBeforeSibling =
          failStdout.some((text) => text.includes("rust/sqlcipher")) &&
          failStderr.some((text) => text.includes("boom"));
        siblingCompleted = true;
      }
      return { status: 0, stdout: "", stderr: "", durationMs: 5 };
    },
    MACOS_TAIL_LANES,
    {
      stdout: { write: (text) => failStdout.push(text) },
      stderr: { write: (text) => failStderr.push(text) },
    },
  );
  assert.equal(failCode, 1);
  assert.equal(siblingCompleted, true);
  assert.equal(flushedBeforeSibling, true);

  const justExe = "/opt/homebrew/bin/just";
  const baseSha = "55eaf37dc760aa2adbb960f633369be29aa49831";
  const parseShellWords = (line) =>
    [...line.matchAll(/"([^"]*)"|'([^']*)'|(\S+)/gu)].map(
      (match) => match[1] ?? match[2] ?? match[3],
    );
  for (const lane of MACOS_TAIL_LANES) {
    for (const step of lane.steps) {
      const expectedWords = parseShellWords(
        step.justCommand
          .replaceAll("{{just_executable()}}", justExe)
          .replaceAll("{{quote(base)}}", baseSha),
      );
      const [actualCommand, actualArgs] = step.build(justExe, baseSha);
      assert.deepEqual(
        [actualCommand, ...actualArgs],
        expectedWords,
        `${lane.name}/${step.name}`,
      );
    }
  }

  const signalSource = new EventEmitter();
  const sigStdout = [];
  const sigStderr = [];
  const cancelled = [];
  const startedAfterSignal = [];
  const sigPromise = runMacosTail(
    "/tmp/repo",
    justExe,
    baseSha,
    async (command, args, _cwd, tracker) => {
      const key = `${command} ${args.join(" ")}`;
      startedAfterSignal.push(key);
      tracker.pushStdout(`partial-out:${key}\n`);
      tracker.pushStderr(`partial-err:${key}\n`);
      return new Promise((resolveRun) => {
        tracker.setCancel((signal) => {
          cancelled.push([key, signal]);
          resolveRun({
            status: 1,
            stdout: `partial-out:${key}\n`,
            stderr: `partial-err:${key}\n`,
            durationMs: 12,
          });
        });
      });
    },
    MACOS_TAIL_LANES,
    {
      stdout: { write: (text) => sigStdout.push(text) },
      stderr: { write: (text) => sigStderr.push(text) },
      handleSignals: true,
      signalSource,
    },
  );
  await new Promise((resolve) => setTimeout(resolve, 15));
  signalSource.emit("SIGTERM");
  const sigCode = await sigPromise;
  assert.equal(sigCode, 1);
  assert.equal(cancelled.length, 3);
  assert.ok(cancelled.every(([, signal]) => signal === "SIGTERM"));
  assert.equal(startedAfterSignal.length, 3);
  assert.equal(
    sigStdout.filter((text) => text.includes("interrupted=SIGTERM")).length,
    3,
  );
  assert.equal(
    sigStdout.filter((text) => text.includes("partial-out:")).length,
    3,
  );
  assert.equal(
    sigStderr.filter((text) => text.includes("partial-err:")).length,
    3,
  );
  assert.equal(signalSource.listenerCount("SIGTERM"), 0);
  assert.equal(signalSource.listenerCount("SIGINT"), 0);

  const korean = Buffer.from("한글경계분할테스트", "utf8");
  const splitUtf8 = [
    korean.subarray(0, 4),
    korean.subarray(4, 11),
    korean.subarray(11),
  ];
  assert.equal(decodeChunks(splitUtf8), "한글경계분할테스트");
  assert.equal(decodeChunks(splitUtf8).includes("\uFFFD"), false);

  const sampleTable = parseProcessTable(
    "  100 1\n  200 100\n  300 200\n  201 100\n",
  );
  assert.deepEqual(descendantPidsPostOrder(100, sampleTable), [300, 200, 201]);
  const killedOrder = [];
  killProcessTree(100, "SIGTERM", {
    listProcesses: () => sampleTable,
    killPid: (pid, signal) => killedOrder.push([pid, signal]),
  });
  assert.deepEqual(killedOrder, [
    [300, "SIGTERM"],
    [200, "SIGTERM"],
    [201, "SIGTERM"],
    [100, "SIGTERM"],
  ]);

  const realSignalSource = new EventEmitter();
  const realStdout = [];
  const realStderr = [];
  const pidScratch = mkdtempSync(join(tmpdir(), "tail-sig-tree-"));
  const grandchildPidFile = join(pidScratch, "grandchild.pid");
  const readyFile = join(pidScratch, "ready");
  const trapScript = join(pidScratch, "trap-child.sh");
  writeFileSync(
    trapScript,
    [
      "#!/bin/sh",
      "sleep 30 &",
      `echo $! > "${grandchildPidFile}"`,
      "trap 'printf \"FINAL_DIAGNOSTIC_ON_SIGTERM\\n\" >&2; exit 143' TERM",
      `touch "${readyFile}"`,
      "while :; do sleep 0.05; done",
      "",
    ].join("\n"),
    { mode: 0o755 },
  );
  try {
    const customLanes = [
      {
        name: "real-sig",
        steps: [
          {
            name: "trap-step",
            justCommand: "sh trap-child.sh",
            build: () => ["sh", [trapScript]],
          },
        ],
      },
    ];
    const realPromise = runMacosTail(
      pidScratch,
      justExe,
      baseSha,
      spawnBuffered,
      customLanes,
      {
        stdout: { write: (text) => realStdout.push(text) },
        stderr: { write: (text) => realStderr.push(text) },
        handleSignals: true,
        signalSource: realSignalSource,
        signalGraceMs: 1500,
      },
    );
    const deadline = Date.now() + 5000;
    while (!existsSync(readyFile) && Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    assert.equal(existsSync(readyFile), true);
    const grandchildPid = Number(
      readFileSync(grandchildPidFile, "utf8").trim(),
    );
    assert.ok(Number.isInteger(grandchildPid) && grandchildPid > 0);
    realSignalSource.emit("SIGTERM");
    const realCode = await realPromise;
    assert.equal(realCode, 1);
    assert.ok(
      realStdout
        .join("")
        .includes("[gate-macos-tail:real-sig/trap-step] interrupted=SIGTERM"),
      realStdout.join(""),
    );
    assert.ok(
      realStderr.join("").includes("FINAL_DIAGNOSTIC_ON_SIGTERM"),
      realStderr.join(""),
    );
    let grandchildAlive = true;
    const waitEnd = Date.now() + 2000;
    while (grandchildAlive && Date.now() < waitEnd) {
      try {
        process.kill(grandchildPid, 0);
        await new Promise((resolve) => setTimeout(resolve, 25));
      } catch (error) {
        if (error.code === "ESRCH") {
          grandchildAlive = false;
        } else {
          throw error;
        }
      }
    }
    assert.equal(grandchildAlive, false);
  } finally {
    rmSync(pidScratch, { recursive: true, force: true });
  }
});
