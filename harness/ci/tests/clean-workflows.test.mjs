import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import {
  FRESH_STEPS,
  runHarnessCheck,
} from "../../../.claude/hooks/lib/check-sandbox.mjs";
import { dumpJustfile, renderLine } from "../../check-list/list.mjs";
import { knownGaps } from "../../known-gaps/list.mjs";
import { CACHE_PATHS, MACOS_CACHE_PATHS } from "../build-cache.mjs";
import {
  APP_LINUX_JOBS,
  HOOKS_LINUX_JOBS,
  LINUX_COVERAGE_JOBS,
  LINUX_TEST_JOBS,
  LINUX_XTASK_JOBS,
  MASTER_APP_LINUX_JOBS,
  MASTER_HOOKS_LINUX_JOBS,
  MASTER_SCREEN_JOBS,
  SCREEN_JOBS,
} from "../split-jobs.mjs";
import { installActionSpec, readTools } from "../tools.mjs";
import {
  readPolicy,
  repositoryFindings,
  workflowFindings,
} from "../workflow-policy/check.mjs";
import { childEnvironment, repoRoot, scratch } from "./signature-repo.mjs";

const policy = readPolicy(repoRoot);
const toolSpec = installActionSpec(readTools(repoRoot));
const workflows = [
  [
    ".github/workflows/ci.yml",
    "linux-static",
    "ubuntu-24.04-arm",
    "just linux-clippy-check",
  ],
  [
    ".github/workflows/ci.yml",
    "linux-arch",
    "ubuntu-24.04-arm",
    "just linux-arch-check",
  ],
  ...LINUX_TEST_JOBS.map((name, index) => [
    ".github/workflows/ci.yml",
    name,
    "ubuntu-24.04-arm",
    `node harness/ci/linux/offline.mjs just base="$BASE" linux-test-part ${index + 1}/${LINUX_TEST_JOBS.length}`,
  ]),
  ...LINUX_XTASK_JOBS.map((name, index) => [
    ".github/workflows/ci.yml",
    name,
    "ubuntu-24.04",
    `node harness/ci/linux/offline.mjs just base="$BASE" linux-test-xtask-part ${index + 1}/${LINUX_XTASK_JOBS.length}`,
  ]),
  ...LINUX_COVERAGE_JOBS.map((name, index) => [
    ".github/workflows/ci.yml",
    name,
    "ubuntu-24.04-arm",
    `node harness/ci/linux/offline.mjs just coverage-check --shard ${index + 1}/${LINUX_COVERAGE_JOBS.length} --write target/coverage/shard.json`,
  ]),
  [
    ".github/workflows/ci.yml",
    "master-static",
    "ubuntu-24.04-arm",
    'just base="$BASE" check-gate static',
  ],
  ...MASTER_SCREEN_JOBS.map((name, index) => [
    ".github/workflows/ci.yml",
    name,
    "ubuntu-24.04",
    `just base="$BASE" check-gate screen ${index + 1}/${MASTER_SCREEN_JOBS.length}`,
  ]),
  ...MASTER_APP_LINUX_JOBS.map((name, index) => [
    ".github/workflows/ci.yml",
    name,
    "ubuntu-24.04-arm",
    `just base="$BASE" check-gate app-linux ${index + 1}/${MASTER_APP_LINUX_JOBS.length}`,
  ]),
  ...MASTER_HOOKS_LINUX_JOBS.map((name, index) => [
    ".github/workflows/ci.yml",
    name,
    "ubuntu-24.04",
    `just base="$BASE" check-gate hooks-linux-${index + 1}`,
  ]),
  [
    ".github/workflows/ci.yml",
    "macos",
    "macos-15",
    'just base="$BASE" check-gate macos',
  ],
  [
    ".github/workflows/merge-gate.yml",
    "merge-gate-static",
    "ubuntu-24.04-arm",
    'just base="$BASE" check-gate static',
  ],
  [
    ".github/workflows/merge-gate.yml",
    "merge-gate-test-diff",
    "ubuntu-24.04-arm",
    'just base="$BASE" check-gate test-diff-linux',
  ],
  [
    ".github/workflows/merge-gate.yml",
    "merge-gate-macos",
    "macos-15",
    'just base="$BASE" check-gate macos',
  ],
  ...SCREEN_JOBS.map((name, index) => [
    ".github/workflows/merge-gate.yml",
    name,
    "ubuntu-24.04",
    `just base="$BASE" check-gate screen ${index + 1}/${SCREEN_JOBS.length}`,
  ]),
  ...APP_LINUX_JOBS.map((name, index) => [
    ".github/workflows/merge-gate.yml",
    name,
    "ubuntu-24.04-arm",
    `just base="$BASE" check-gate app-linux ${index + 1}/${APP_LINUX_JOBS.length}`,
  ]),
  ...HOOKS_LINUX_JOBS.map((name, index) => [
    ".github/workflows/merge-gate.yml",
    name,
    "ubuntu-24.04",
    `just base="$BASE" check-gate hooks-linux-${index + 1}`,
  ]),
  [
    ".github/workflows/nightly.yml",
    "linux",
    "ubuntu-24.04-arm",
    "just linux-check",
  ],
  [
    ".github/workflows/nightly.yml",
    "macos",
    "macos-15",
    "just base=HEAD check",
  ],
];

const readWorkflow = (path) =>
  JSON.parse(readFileSync(join(repoRoot, path), "utf8"));

const findings = (path, workflow) =>
  workflowFindings(
    path,
    `${JSON.stringify(workflow, undefined, 2)}\n`,
    policy,
    toolSpec,
  );

const CACHE_ACTIONS =
  /^actions\/cache\/(?:restore|save)@55cc8345863c7cc4c66a329aec7e433d2d1c52a9$/u;

test("remote checks run on hosted runners and restore only master-built caches that the trust step checks", () => {
  assert.deepEqual(repositoryFindings(repoRoot, policy, toolSpec), []);
  for (const [path, name, runner, command] of workflows) {
    const workflow = readWorkflow(path);
    const job = workflow.jobs[name];
    assert.equal(job["runs-on"], runner, `${path} ${name}`);
    assert.ok(
      job.steps.some((step) => step.uses?.startsWith("actions/checkout@")),
    );
    assert.ok(
      job.steps.some((step) => step.run === command),
      `${path} ${name}`,
    );
    const caches = job.steps.filter((step) =>
      step.uses?.startsWith("actions/cache"),
    );
    const expectedCachePaths =
      name === "macos" || name === "merge-gate-macos"
        ? MACOS_CACHE_PATHS
        : CACHE_PATHS;
    for (const step of caches) {
      assert.match(step.uses, CACHE_ACTIONS);
      assert.equal(step.with.path, expectedCachePaths.join("\n"));
    }
    const withoutCache = {
      ...job,
      steps: job.steps.filter((step) => !caches.includes(step)),
    };
    assert.doesNotMatch(
      JSON.stringify(withoutCache),
      /seed-target|sccache|actions\/cache|rust-cache|CARGO_TARGET_DIR|RUSTC_WRAPPER/u,
    );
  }
  for (const [path, name] of [
    [".github/workflows/nightly.yml", "linux"],
    [".github/workflows/nightly.yml", "macos"],
  ])
    assert.doesNotMatch(
      JSON.stringify(readWorkflow(path).jobs[name]),
      /actions\/cache/u,
    );
});

test("workflow policy rejects unlisted or unguarded cache steps, seed commands, and self-hosted runners", () => {
  for (const [path, name] of workflows) {
    const restored = readWorkflow(path);
    restored.jobs[name].steps.push({
      name: "restore compiled target",
      uses: `actions/cache@${"a".repeat(40)}`,
    });
    assert.ok(
      findings(path, restored).some((rule) =>
        rule.startsWith("unlisted-action:"),
      ),
      `${path} ${name} cache`,
    );
    const saved = readWorkflow(path);
    saved.jobs[name].steps.push({
      name: "save compiled target",
      uses: "actions/cache/save@55cc8345863c7cc4c66a329aec7e433d2d1c52a9",
      with: { path: CACHE_PATHS.join("\n") },
    });
    assert.ok(
      findings(path, saved).includes(`cache:${name}`),
      `${path} ${name} unguarded save`,
    );
    const untrusted = readWorkflow(path);
    const at = untrusted.jobs[name].steps.findIndex(
      (step) => step.run === "node harness/ci/build-cache.mjs restore",
    );
    if (at >= 0) {
      untrusted.jobs[name].steps.splice(at, 1);
      assert.ok(
        findings(path, untrusted).includes(`cache:${name}`),
        `${path} ${name} untrusted restore`,
      );
    }
    const seeded = readWorkflow(path);
    seeded.jobs[name].steps.push({ name: "seed", run: "just seed-target" });
    assert.ok(
      findings(path, seeded).includes(`command:${name}`),
      `${path} ${name} seed`,
    );
    const selfHosted = readWorkflow(path);
    selfHosted.jobs[name]["runs-on"] = "self-hosted";
    assert.ok(
      findings(path, selfHosted).includes(`runner:${name}`),
      `${path} ${name} runner`,
    );
  }
});

test("fresh and remote check entrypoints do not request a build seed", () => {
  const recipes = dumpJustfile(join(repoRoot, "justfile")).recipes;
  for (const name of [
    "fresh-build",
    "fresh-cargo",
    "fresh-all",
    "fresh-node",
    "check",
    "check-ts",
    "check-fast",
    "linux-check",
    "linux-test",
    "coverage-check",
    "mutants-shard",
    "mutants-daily",
  ]) {
    assert.ok(recipes[name], name);
    assert.doesNotMatch(
      JSON.stringify(recipes[name]),
      /seed-target|seed\.py|sccache/u,
      name,
    );
  }
});

test("the known dependency-artifact gap is listed and full cleanup is manual", () => {
  const gaps = knownGaps(repoRoot);
  assert.ok(
    gaps.some(
      (gap) =>
        gap.location.startsWith("docs/adr/0133-shared-compile-cache.md:") &&
        gap.text.includes("외부 의존성 산출물") &&
        gap.text.startsWith(
          "`fresh-cargo`와 종료 훅의 `cargo clean --workspace` 뒤에도 외부 의존성 산출물이 남는다.",
        ),
    ),
  );
  const gap = gaps.find((entry) =>
    entry.location.startsWith("docs/adr/0133-shared-compile-cache.md:"),
  );
  assert.ok(gap);
  assert.match(gap.text, /`just fresh-all`/u);
  assert.match(
    gap.text,
    /원격 CI와 조건이 충족된 밤 전체 검사는 로컬 오염 산출물을 재사용하지 않는다/u,
  );
  assert.match(gap.text, /외부 의존성 전체의 무결성을 증명하지는 않는다\.$/u);
  const recipes = dumpJustfile(join(repoRoot, "justfile")).recipes;
  assert.deepEqual(recipes["fresh-all"].body.map(renderLine), [
    "cargo clean --locked",
    "cargo llvm-cov clean --locked",
  ]);
  assert.deepEqual(
    recipes["fresh-build"].dependencies.map((dependency) => dependency.recipe),
    ["fresh-cargo", "fresh-node"],
  );
  assert.doesNotMatch(
    readFileSync(join(repoRoot, "lefthook.yml"), "utf8"),
    /fresh-all/u,
  );
  assert.doesNotMatch(
    readFileSync(join(repoRoot, ".claude/hooks/lib/check-sandbox.mjs"), "utf8"),
    /fresh-all/u,
  );
  assert.deepEqual(FRESH_STEPS, [
    ["cargo", "clean", "--locked", "--offline", "--workspace"],
    ["cargo", "llvm-cov", "clean", "--locked", "--offline", "--workspace"],
    [
      "pnpm",
      "install",
      "--frozen-lockfile",
      "--force",
      "--offline",
      "--ignore-scripts",
    ],
  ]);
});

test("the default stop check selects workspace cleanup before starting a sandbox", () => {
  const directory = scratch("h51-stop-default-");
  try {
    const missing = join(directory, "missing-worktree");
    const places = {
      temporary: directory,
      writable: [],
      denied: [],
      unreadable: [],
    };
    const result = runHarnessCheck(places, missing, "HEAD");
    assert.equal(result.status, 1);
    assert.equal(
      result.output.split("\n")[0],
      "$ cargo clean --locked --offline --workspace",
    );
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("workspace cleanup preserves external dependency artifacts and manual full cleanup removes them", () => {
  const directory = scratch("h51-clean-");
  const workspace = join(directory, "workspace");
  const dependency = join(directory, "dependency");
  try {
    mkdirSync(join(workspace, "src"), { recursive: true });
    mkdirSync(join(dependency, "src"), { recursive: true });
    writeFileSync(
      join(workspace, "rust-toolchain.toml"),
      readFileSync(join(repoRoot, "rust-toolchain.toml")),
    );
    writeFileSync(
      join(workspace, "Cargo.toml"),
      '[package]\nname="h51-workspace"\nversion="0.1.0"\nedition="2024"\n[dependencies]\nh51-dependency={path="../dependency"}\n[workspace]\n',
    );
    writeFileSync(
      join(workspace, "src/lib.rs"),
      "pub fn value() -> u32 { h51_dependency::value() }\n",
    );
    writeFileSync(
      join(dependency, "Cargo.toml"),
      '[package]\nname="h51-dependency"\nversion="0.1.0"\nedition="2024"\n[workspace]\n',
    );
    writeFileSync(
      join(dependency, "src/lib.rs"),
      "pub fn value() -> u32 { 7 }\n",
    );
    const env = childEnvironment({
      CARGO_BUILD_JOBS: "4",
      NEXTEST_TEST_THREADS: "4",
      CARGO_HOME: join(directory, "cargo-home"),
    });
    const run = (command, args) => {
      const result = spawnSync(command, args, {
        cwd: workspace,
        env,
        encoding: "utf8",
      });
      assert.equal(
        result.status,
        0,
        `${command}: ${result.stdout}\n${result.stderr}`,
      );
    };
    run("cargo", ["generate-lockfile", "--offline"]);
    run("cargo", ["build", "--locked", "--offline"]);
    const deps = join(workspace, "target/debug/deps");
    const dependencyExists = () =>
      existsSync(deps) &&
      readdirSync(deps).some((name) =>
        /^libh51_dependency-.*\.rlib$/u.test(name),
      );
    assert.equal(dependencyExists(), true);
    const just = (recipe) =>
      run("just", [
        "--justfile",
        join(repoRoot, "justfile"),
        "--working-directory",
        workspace,
        recipe,
      ]);
    just("fresh-cargo");
    assert.equal(dependencyExists(), true);
    just("fresh-all");
    assert.equal(dependencyExists(), false);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
