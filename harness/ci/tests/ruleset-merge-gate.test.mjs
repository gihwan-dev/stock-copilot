import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import { cpSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../test-temp.mjs";
import {
  APPROVALS_FILE,
  MASTER_REF,
  approvalOnlyPath,
  gitRepository,
  masterMacosScopeFor,
  parseRawDiff,
  scopeFor,
} from "../approval-scope.mjs";
import {
  checkRun,
  failureCode,
  remoteCheckFrom,
  WORKFLOWS,
} from "../remote-check.mjs";
import {
  GATE_APPROVAL_SKIPPED_JOBS,
  GATE_MACOS_SCOPE_CONDITION,
  GATE_NEEDS,
  GATE_PARTS,
  GATE_SCOPE_JOB,
  LINUX_PARTS,
  PART_STEPS,
} from "../split-jobs.mjs";
import { partProblems } from "../merge-gate-verdict.mjs";
import { installActionSpec, readTools } from "../tools.mjs";
import {
  readPolicy,
  repositoryFindings,
  workflowFindings,
} from "../workflow-policy/check.mjs";
import { childEnvironment, gitIn, repoRoot, write } from "./signature-repo.mjs";

const CI_PATH = ".github/workflows/ci.yml";
const GATE_PATH = ".github/workflows/merge-gate.yml";
const HEAVY = "steps.scope.outputs.heavy != 'no'";
const SCOPE_STEP = {
  name: "scope",
  id: "scope",
  run: "node harness/ci/approval-scope.mjs",
  env: {
    EVENT_NAME: "${{ github.event_name }}",
    REF: "${{ github.ref }}",
    SHA: "${{ github.sha }}",
  },
};
const CACHE_SAVE = {
  name: ["build cache prune", "build cache save"],
  if: "github.event_name == 'push' && github.ref == 'refs/heads/master'",
};
const HEAVY_GUARDED = `${HEAVY} && steps.cache-guard.outputs.allowed == 'yes'`;
const CACHE_RESTORE = ["build cache", "build cache times"];
const expectedCondition = (step) => {
  if (LINUX_ALWAYS.includes(step.name)) return undefined;
  if (CACHE_RESTORE.includes(step.name)) return HEAVY_GUARDED;
  return CACHE_SAVE.name.includes(step.name) ? CACHE_SAVE.if : HEAVY;
};
const LINUX_ALWAYS = [
  "checkout",
  "node",
  "scope",
  "tools",
  "hook config and hashes",
  "checked",
];

const readJson = (path) =>
  JSON.parse(readFileSync(join(repoRoot, path), "utf8"));
const policy = readPolicy(repoRoot);
const toolSpec = installActionSpec(readTools(repoRoot));
const ci = readJson(CI_PATH);
const gate = readJson(GATE_PATH);
const findings = (path, workflow) =>
  workflowFindings(
    path,
    `${JSON.stringify(workflow, undefined, 2)}\n`,
    policy,
    toolSpec,
  );

test("macOS 전체 검사는 merge/** 푸시에서만 도는 merge-gate 워크플로에 있고 PR 이벤트가 없다", () => {
  assert.deepEqual(gate.on, { push: { branches: ["merge/**"] } });
  assert.deepEqual(Object.keys(gate.jobs), [...GATE_NEEDS, "merge-gate"]);
  const scopeJob = gate.jobs[GATE_SCOPE_JOB];
  assert.equal(scopeJob.if, undefined);
  assert.equal(scopeJob.needs, undefined);
  assert.equal(scopeJob.permissions, undefined);
  assert.equal(scopeJob["runs-on"], "ubuntu-24.04-arm");
  assert.equal(scopeJob["timeout-minutes"], 10);
  assert.deepEqual(scopeJob.outputs, {
    heavy: "${{ steps.scope.outputs.heavy }}",
    checked: "${{ steps.checked.outputs.checked }}",
  });
  assert.deepEqual(
    scopeJob.steps.map((entry) => [entry.name, entry.if]),
    [
      ["checkout", undefined],
      ["scope", undefined],
      ["checked", undefined],
    ],
  );
  assert.equal(scopeJob.steps[0].with["fetch-depth"], 0);
  assert.equal(
    scopeJob.steps[0].with["sparse-checkout"],
    ".github/workflows\nharness/ci\nharness/coverage",
  );
  assert.deepEqual(scopeJob.steps[1], SCOPE_STEP);
  assert.equal(
    scopeJob.steps[2].run,
    "node harness/ci/merge-gate-verdict.mjs checked",
  );
  const recipes = {
    "merge-gate-static": "check-gate static",
    "merge-gate-test-diff": "check-gate test-diff-linux",
    "merge-gate-macos": "check-gate macos",
    "merge-gate-screen-1": "check-gate screen 1/2",
    "merge-gate-screen-2": "check-gate screen 2/2",
    "merge-gate-app-linux-1": "check-gate app-linux 1/2",
    "merge-gate-app-linux-2": "check-gate app-linux 2/2",
    "merge-gate-hooks-linux-1": "check-gate hooks-linux-1",
  };
  assert.deepEqual(Object.keys(recipes), GATE_PARTS);
  for (const [name, recipe] of Object.entries(recipes)) {
    const job = gate.jobs[name];
    if (GATE_APPROVAL_SKIPPED_JOBS.includes(name)) {
      assert.deepEqual(job.needs, [GATE_SCOPE_JOB]);
      assert.equal(job.if, GATE_MACOS_SCOPE_CONDITION);
    } else {
      assert.equal(job.needs, undefined);
      assert.equal(job.if, undefined);
    }
    assert.equal(
      job["runs-on"],
      GATE_APPROVAL_SKIPPED_JOBS.includes(name)
        ? "macos-15"
        : name.startsWith("merge-gate-screen-") ||
            name === "merge-gate-hooks-linux-1"
          ? "ubuntu-24.04"
          : "ubuntu-24.04-arm",
    );
    assert.equal(job["timeout-minutes"], 60);
    const step = PART_STEPS[name][1];
    const names = job.steps.map((entry) => entry.name);
    assert.ok(names.indexOf("branch checkout") < names.indexOf(step));
    assert.ok(names.indexOf("range") < names.indexOf(step));
    assert.ok(
      job.steps.some(
        (entry) =>
          entry.name === step && entry.run === `just base="$BASE" ${recipe}`,
      ),
    );
  }
  assert.deepEqual(gate.jobs["merge-gate"].needs, GATE_NEEDS);
  assert.equal(gate.jobs["merge-gate"].if, "always()");
  assert.deepEqual(gate.concurrency, {
    group: "${{ github.workflow }}-${{ github.ref }}",
    "cancel-in-progress": true,
  });
  assert.equal("macos-branch" in ci.jobs, false);
  assert.equal("merge-gate" in ci.jobs, false);
  assert.equal(
    ci.jobs.macos.if,
    "github.event_name == 'push' && github.ref == 'refs/heads/master'",
  );
  assert.deepEqual(ci.on, {
    push: { branches: ["master", "merge/**"] },
    pull_request: { branches: ["master"] },
  });
  assert.deepEqual(policy.expected[GATE_PATH], gate);
  assert.deepEqual(policy.expected[CI_PATH], ci);
  assert.deepEqual(repositoryFindings(repoRoot, policy, toolSpec), []);
});

test("linux와 merge-gate는 판정 단계 뒤의 무거운 단계를 판정 결과로만 건너뛴다", () => {
  for (const name of GATE_PARTS) {
    const gateSteps = gate.jobs[name].steps;
    assert.deepEqual(gateSteps[2], SCOPE_STEP);
    assert.deepEqual(
      gateSteps.slice(0, 2).map((step) => [step.name, step.if]),
      [
        ["checkout", undefined],
        ["node", undefined],
      ],
    );
    assert.deepEqual(
      [gateSteps.at(-1).name, gateSteps.at(-1).if],
      ["checked", undefined],
    );
    for (const step of gateSteps.slice(3, -1))
      assert.equal(
        step.if,
        CACHE_RESTORE.includes(step.name) ? HEAVY_GUARDED : HEAVY,
        step.name,
      );
  }
  for (const name of LINUX_PARTS)
    assert.deepEqual(ci.jobs[name].steps[2], SCOPE_STEP, name);
  const linuxSteps = LINUX_PARTS.flatMap((name) => ci.jobs[name].steps);
  for (const step of linuxSteps) {
    assert.equal(step.if, expectedCondition(step), step.name);
  }
  for (const name of [
    "container visual regression",
    "linux clippy check",
    "linux arch check",
    "linux tests without network",
    "linux xtask tests without network",
    "linux coverage without network",
    "coverage shard emit",
  ]) {
    assert.ok(
      linuxSteps.some((step) => step.name === name && step.if === HEAVY),
    );
  }
  assert.ok(policy.conditions.includes(HEAVY));
  assert.ok(policy.commands.includes(SCOPE_STEP.run));
  assert.equal(
    policy.conditions.includes(
      "github.event_name == 'push' && github.ref != 'refs/heads/master'",
    ),
    false,
  );
});

test("워크플로 정책은 merge-gate의 PR 이벤트·트리거 확대·동시성 누락·조건 변경을 거부한다", () => {
  assert.deepEqual(findings(GATE_PATH, gate), []);
  const withPr = structuredClone(gate);
  withPr.on.pull_request = { branches: ["master"] };
  assert.ok(findings(GATE_PATH, withPr).includes("event:merge-gate-push-only"));
  for (const branches of [["**"], ["master", "merge/**"], ["merge/*"], []]) {
    const widened = structuredClone(gate);
    widened.on.push.branches = branches;
    assert.ok(
      findings(GATE_PATH, widened).includes("event:push.branches"),
      JSON.stringify(branches),
    );
  }
  const drifted = structuredClone(policy);
  drifted.mergeGatePushBranches = ["**"];
  const driftedGate = structuredClone(gate);
  driftedGate.on.push.branches = ["**"];
  assert.ok(
    workflowFindings(
      GATE_PATH,
      `${JSON.stringify(driftedGate, undefined, 2)}\n`,
      drifted,
      toolSpec,
    ).includes("event:push.branches"),
  );
  const noConcurrency = structuredClone(gate);
  delete noConcurrency.concurrency;
  assert.ok(
    findings(GATE_PATH, noConcurrency).includes("missing-key:top.concurrency"),
  );
  const conditional = structuredClone(gate);
  conditional.jobs["merge-gate"].if = "github.event_name == 'pull_request'";
  assert.ok(findings(GATE_PATH, conditional).includes("condition:merge-gate"));
  const alwaysSkipped = structuredClone(gate);
  alwaysSkipped.jobs["merge-gate"].steps.at(-1).if = "false";
  assert.ok(
    findings(GATE_PATH, alwaysSkipped).includes("condition:merge-gate"),
  );
  assert.equal(policy.conditions.includes(GATE_MACOS_SCOPE_CONDITION), false);
  for (const macosJob of GATE_APPROVAL_SKIPPED_JOBS) {
    assert.equal(
      policy.jobConditions[`${GATE_PATH}#${macosJob}`],
      GATE_MACOS_SCOPE_CONDITION,
      macosJob,
    );
    const macosFailOpen = structuredClone(gate);
    macosFailOpen.jobs[macosJob].if =
      "needs.merge-gate-scope.outputs.heavy == 'yes'";
    assert.ok(
      findings(GATE_PATH, macosFailOpen).includes(`condition:${macosJob}`),
      macosJob,
    );
    const macosMissingNeeds = structuredClone(gate);
    delete macosMissingNeeds.jobs[macosJob].needs;
    assert.ok(
      findings(GATE_PATH, macosMissingNeeds).includes(`needs:${macosJob}`),
      macosJob,
    );
    const scopeOnStep = structuredClone(gate);
    scopeOnStep.jobs[macosJob].steps[0].if = GATE_MACOS_SCOPE_CONDITION;
    assert.ok(
      findings(GATE_PATH, scopeOnStep).includes(`condition:${macosJob}`),
      macosJob,
    );
  }
  const scopeOnStatic = structuredClone(gate);
  scopeOnStatic.jobs["merge-gate-static"].needs = [GATE_SCOPE_JOB];
  scopeOnStatic.jobs["merge-gate-static"].if = GATE_MACOS_SCOPE_CONDITION;
  assert.ok(
    findings(GATE_PATH, scopeOnStatic).includes("condition:merge-gate-static"),
  );
  const verdictMissingScope = structuredClone(gate);
  verdictMissingScope.jobs["merge-gate"].needs = verdictMissingScope.jobs[
    "merge-gate"
  ].needs.filter((name) => name !== GATE_SCOPE_JOB);
  assert.ok(
    findings(GATE_PATH, verdictMissingScope).includes(
      "needs:merge-gate-verdict",
    ),
  );
  const ciNoConcurrency = structuredClone(ci);
  delete ciNoConcurrency.concurrency;
  assert.ok(
    findings(CI_PATH, ciNoConcurrency).includes("missing-key:top.concurrency"),
  );
});

const SHA = "a".repeat(40);
const MASTER = "b".repeat(40);
const OTHER = "c".repeat(40);
const event = {
  name: "push",
  ref: "refs/heads/merge/approve-H-99",
  sha: SHA,
};
const change = (path, status = "M", newMode = "100644") => ({
  oldMode: status === "A" ? "000000" : "100644",
  newMode,
  status,
  path,
});
const fakeRepository = (overrides = {}) => ({
  head: () => SHA,
  parents: () => [MASTER],
  remoteMaster: () => MASTER,
  changes: () => [
    change(APPROVALS_FILE),
    change("harness/test-diff/bundles/H-99.toml", "A"),
  ],
  ...overrides,
});

test("승인 기록 경로만 빠른 경로 대상으로 본다", () => {
  for (const path of [
    "harness/test-diff/approvals.toml",
    "harness/test-diff/bundles/H-99.toml",
    "harness/test-diff/bundles/S-12.r2.toml",
  ]) {
    assert.equal(approvalOnlyPath(path), true, path);
  }
  for (const path of [
    "harness/test-diff/approvals.toml.bak",
    "harness/test-diff/bundles/H-99.json",
    "harness/test-diff/bundles/nested/H-99.toml",
    "harness/test-diff/bundles/.toml",
    "harness/test-diff/bundles/../approvals.toml",
    "harness/test-diff/repository/approvals.toml",
    "harness/test-diff/other.toml",
    "docs/workflow.md",
    "crates/domain/src/lib.rs",
  ]) {
    assert.equal(approvalOnlyPath(path), false, path);
  }
});

test("첫 부모가 origin/master 머리이고 승인 기록만 바꾼 단일 부모 푸시만 무거운 단계를 건너뛴다", () => {
  assert.equal(scopeFor(event, fakeRepository()).heavy, "no");
  const heavy = (candidate, repository = fakeRepository()) =>
    assert.equal(scopeFor(candidate, repository).heavy, "yes");
  heavy({ ...event, name: "pull_request" });
  heavy({ ...event, name: "workflow_dispatch" });
  heavy({ ...event, ref: "refs/heads/master" });
  heavy({ ...event, ref: "refs/heads/merge/H-99" });
  heavy({ ...event, ref: "refs/heads/approve-H-99" });
  heavy({ ...event, ref: "refs/tags/merge/approve-H-99" });
  heavy({ ...event, sha: "short" });
  heavy(event, fakeRepository({ head: () => OTHER }));
  heavy(event, fakeRepository({ head: () => undefined }));
  heavy(event, fakeRepository({ parents: () => [MASTER, OTHER] }));
  heavy(event, fakeRepository({ parents: () => [] }));
  heavy(event, fakeRepository({ parents: () => undefined }));
  heavy(event, fakeRepository({ parents: () => [OTHER] }));
  heavy(event, fakeRepository({ remoteMaster: () => undefined }));
  heavy(event, fakeRepository({ remoteMaster: () => OTHER }));
  heavy(event, fakeRepository({ changes: () => [] }));
  heavy(event, fakeRepository({ changes: () => undefined }));
  heavy(
    event,
    fakeRepository({
      changes: () => [change(APPROVALS_FILE), change("docs/workflow.md")],
    }),
  );
  heavy(
    event,
    fakeRepository({
      changes: () => [
        change(APPROVALS_FILE),
        change("crates/domain/src/lib_tests.rs"),
      ],
    }),
  );
  heavy(
    event,
    fakeRepository({
      changes: () => [change("harness/test-diff/bundles/H-1.toml", "D")],
    }),
  );
  heavy(
    event,
    fakeRepository({
      changes: () => [change(APPROVALS_FILE, "T", "120000")],
    }),
  );
  heavy(
    event,
    fakeRepository({
      changes: () => [change(APPROVALS_FILE, "M", "100755")],
    }),
  );
  heavy(
    event,
    fakeRepository({
      changes: () => [
        change("harness/test-diff/bundles/H-1.toml", "A", "120000"),
      ],
    }),
  );
  heavy(
    event,
    fakeRepository({
      changes: () => [
        change("harness/test-diff/bundles/H-1.toml", "A", "160000"),
      ],
    }),
  );
});

test("diff-tree 원시 출력은 형식이 어긋나면 해석하지 않는다", () => {
  const blob = "1".repeat(40);
  const empty = "0".repeat(40);
  assert.deepEqual(
    parseRawDiff(
      `:100644 100644 ${blob} ${blob} M\0${APPROVALS_FILE}\0:000000 100644 ${empty} ${blob} A\0harness/test-diff/bundles/H-1.toml\0`,
    ),
    [change(APPROVALS_FILE), change("harness/test-diff/bundles/H-1.toml", "A")],
  );
  assert.deepEqual(parseRawDiff(""), []);
  assert.equal(parseRawDiff(`garbage\0${APPROVALS_FILE}\0`), undefined);
  assert.equal(
    parseRawDiff(`:100644 100644 ${blob} ${blob} M\0${APPROVALS_FILE}`),
    undefined,
  );
  assert.equal(
    parseRawDiff(`:100644 100644 ${blob} ${blob} R100\0a\0b\0`),
    undefined,
  );
});

const makeRepository = () => {
  const directory = mkdtempSync(
    join(realpathSync(tmpdir()), "approval-scope-"),
  );
  gitIn(directory, ["init", "--quiet", "--initial-branch=work"]);
  write(directory, APPROVALS_FILE, "approvals = []\n");
  write(directory, "crates/domain/src/lib.rs", "pub fn one() {}\n");
  gitIn(directory, ["add", "-A"]);
  gitIn(directory, ["commit", "--quiet", "-m", "base"]);
  const base = gitIn(directory, ["rev-parse", "HEAD"]);
  gitIn(directory, ["update-ref", "refs/remotes/origin/master", base]);
  return { directory, base };
};

const runScope = (directory, sha, ref = event.ref) => {
  const output = join(directory, ".git", "scope-output");
  writeFileSync(output, "");
  const result = spawnSync(
    process.execPath,
    [join(repoRoot, "harness/ci/approval-scope.mjs")],
    {
      cwd: directory,
      encoding: "utf8",
      env: childEnvironment({
        EVENT_NAME: "push",
        REF: ref,
        SHA: sha,
        GITHUB_OUTPUT: output,
      }),
    },
  );
  assert.equal(result.status, 0, result.stderr);
  return { stdout: result.stdout, output: readFileSync(output, "utf8") };
};

test("실제 저장소에서 승인 기록 전용 커밋만 heavy=no를 출력하고 나머지는 전체 검사를 돈다", () => {
  const { directory, base } = makeRepository();
  write(directory, "harness/test-diff/bundles/H-99.toml", 'task = "H-99"\n');
  write(directory, APPROVALS_FILE, "approvals = [1]\n");
  gitIn(directory, ["add", "-A"]);
  gitIn(directory, ["commit", "--quiet", "-m", "approve"]);
  const approval = gitIn(directory, ["rev-parse", "HEAD"]);
  assert.deepEqual(gitRepository(directory).parents(approval), [base]);
  const fast = runScope(directory, approval);
  assert.equal(fast.output, "heavy=no\n");
  assert.match(fast.stdout, /승인 기록 전용 커밋/u);
  assert.equal(runScope(directory, approval, "refs/heads/master").output, "");

  write(directory, "crates/domain/src/lib.rs", "pub fn two() {}\n");
  gitIn(directory, ["add", "-A"]);
  gitIn(directory, ["commit", "--quiet", "--amend", "-m", "mixed"]);
  const mixed = gitIn(directory, ["rev-parse", "HEAD"]);
  const full = runScope(directory, mixed);
  assert.equal(full.output, "");
  assert.match(full.stdout, /crates\/domain\/src\/lib\.rs/u);

  gitIn(directory, ["reset", "--quiet", "--hard", approval]);
  write(directory, APPROVALS_FILE, "approvals = [2]\n");
  gitIn(directory, ["commit", "--quiet", "-am", "second"]);
  const stacked = gitIn(directory, ["rev-parse", "HEAD"]);
  assert.equal(runScope(directory, stacked).output, "");

  gitIn(directory, ["reset", "--quiet", "--hard", base]);
  gitIn(directory, ["checkout", "--quiet", "-b", "side"]);
  write(directory, "harness/test-diff/bundles/H-98.toml", 'task = "H-98"\n');
  gitIn(directory, ["add", "-A"]);
  gitIn(directory, ["commit", "--quiet", "-m", "side"]);
  gitIn(directory, ["checkout", "--quiet", "work"]);
  gitIn(directory, ["reset", "--quiet", "--hard", approval]);
  gitIn(directory, ["merge", "--quiet", "--no-ff", "-m", "merge", "side"]);
  const merge = gitIn(directory, ["rev-parse", "HEAD"]);
  assert.equal(runScope(directory, merge).output, "");
  assert.equal(runScope(directory, approval).output, "");
});

const sha = "d".repeat(40);
const baseRun = {
  run_attempt: 1,
  head_sha: sha,
  event: "push",
  status: "completed",
  conclusion: "success",
  repository: { full_name: "gihwan-dev/stock-copilot" },
  head_repository: { full_name: "gihwan-dev/stock-copilot" },
};
const job = (name, steps, conclusion = "success") => ({
  name,
  status: "completed",
  conclusion: "success",
  head_sha: sha,
  run_attempt: 1,
  steps: steps.map((step) => ({
    name: step,
    status: "completed",
    conclusion,
  })),
});
const ciRun = {
  ...baseRun,
  id: 51,
  head_branch: "merge/H-99",
  path: ".github/workflows/ci.yml",
};
const ciJobs = [
  ...[...LINUX_PARTS, "linux"].map((name) => job(name, PART_STEPS[name])),
  job("diff-mutants-plan", ["range", "diff mutants plan"]),
  job("diff-mutants-verdict", ["diff mutants aggregate"]),
];
const gateWorkflow = WORKFLOWS.find(
  (workflow) => workflow.file === "merge-gate.yml",
);
const gateRun = {
  ...baseRun,
  id: 52,
  head_branch: "merge/H-99",
  path: ".github/workflows/merge-gate.yml",
};
const gateJobs = [...GATE_NEEDS, "merge-gate"].map((name) =>
  job(
    name,
    name === GATE_SCOPE_JOB ? PART_STEPS[name] : ["scope", ...PART_STEPS[name]],
  ),
);
const staticIndex = GATE_NEEDS.indexOf("merge-gate-static");
const gateJob = gateJobs[staticIndex];
const skippedGateJob = {
  ...gateJob,
  steps: [
    { name: "scope", status: "completed", conclusion: "success" },
    { name: "branch checkout", status: "completed", conclusion: "skipped" },
    {
      name: "just check-gate static",
      status: "completed",
      conclusion: "skipped",
    },
    { name: "checked", status: "completed", conclusion: "success" },
  ],
};
const skippedGateJobs = gateJobs.map((entry, index) =>
  index === staticIndex ? skippedGateJob : entry,
);

test("원격 판정은 merge/** 실행의 ci.yml에 macos-branch를 요구하지 않고 merge-gate.yml의 전체 검사를 요구한다", async () => {
  assert.deepEqual(gateWorkflow, {
    file: "merge-gate.yml",
    jobs: [...GATE_NEEDS, "merge-gate"],
  });
  assert.deepEqual(
    WORKFLOWS.map((workflow) => workflow.file),
    ["ci.yml", "signatures.yml", "merge-gate.yml"],
  );
  assert.equal(checkRun(sha, ciRun, ciJobs), true);
  assert.equal(
    checkRun(sha, { ...ciRun, head_branch: "master" }, ciJobs),
    false,
  );
  assert.equal(checkRun(sha, gateRun, gateJobs, gateWorkflow), true);
  assert.equal(checkRun(sha, gateRun, [], gateWorkflow), false);
  for (const index of gateJobs.keys())
    assert.equal(
      checkRun(
        sha,
        gateRun,
        gateJobs.filter((_, position) => position !== index),
        gateWorkflow,
      ),
      false,
    );
  assert.equal(
    checkRun(sha, { ...gateRun, path: CI_PATH }, gateJobs, gateWorkflow),
    false,
  );
  assert.equal(checkRun(sha, gateRun, skippedGateJobs, gateWorkflow), false);
  assert.equal(
    failureCode(sha, gateRun, skippedGateJobs, gateWorkflow),
    "INVALID_EVIDENCE",
  );
  assert.equal(
    failureCode(
      sha,
      gateRun,
      gateJobs.map((entry, index) =>
        index === staticIndex
          ? job("merge-gate-static", ["branch checkout"])
          : entry,
      ),
      gateWorkflow,
    ),
    "MISSING_REQUIRED_STEPS",
  );

  const signatureRun = {
    ...baseRun,
    id: 53,
    head_branch: "merge/H-99",
    path: ".github/workflows/signatures.yml",
  };
  const answers = {
    gateRuns: { total_count: 1, workflow_runs: [gateRun] },
    gateJobs: { total_count: gateJobs.length, jobs: gateJobs },
  };
  const read = async (path) => {
    if (path.includes("workflows/ci.yml/"))
      return { total_count: 1, workflow_runs: [ciRun] };
    if (path.includes("workflows/signatures.yml/"))
      return { total_count: 1, workflow_runs: [signatureRun] };
    if (path.includes("workflows/merge-gate.yml/")) return answers.gateRuns;
    if (path.includes("runs/51/"))
      return { total_count: ciJobs.length, jobs: ciJobs };
    if (path.includes("runs/53/"))
      return {
        total_count: 1,
        jobs: [job("signatures", ["signatures from the base checkout"])],
      };
    if (path.includes("runs/52/")) return answers.gateJobs;
    throw new Error("unexpected request");
  };
  assert.equal(await remoteCheckFrom(sha, read), true);
  answers.gateJobs = {
    total_count: skippedGateJobs.length,
    jobs: skippedGateJobs,
  };
  await assert.rejects(remoteCheckFrom(sha, read), /merge-gate\.yml/u);
  answers.gateJobs = { total_count: gateJobs.length, jobs: gateJobs };
  answers.gateRuns = { total_count: 0, workflow_runs: [] };
  await assert.rejects(remoteCheckFrom(sha, read), /merge-gate\.yml/u);
  answers.gateRuns = {
    total_count: 1,
    workflow_runs: [{ ...gateRun, event: "pull_request" }],
  };
  await assert.rejects(remoteCheckFrom(sha, read), /merge-gate\.yml/u);
});

const heavyStepRuns = (outputs) => {
  const match = /^steps\.scope\.outputs\.heavy != '([a-z]+)'$/u.exec(HEAVY);
  assert.ok(match, HEAVY);
  const value = outputs.heavy ?? "";
  return value.toLowerCase() !== match[1].toLowerCase();
};

test("판정 출력이 없거나 no가 아니면 무거운 단계가 돈다", () => {
  assert.equal(HEAVY, "steps.scope.outputs.heavy != 'no'");
  assert.equal(heavyStepRuns({}), true);
  for (const value of ["", "yes", "true", "1", "No "]) {
    assert.equal(heavyStepRuns({ heavy: value }), true, value);
  }
  assert.equal(heavyStepRuns({ heavy: "no" }), false);
  for (const step of [
    ...GATE_PARTS.flatMap((name) => gate.jobs[name].steps.slice(3, -1)),
    ...LINUX_PARTS.flatMap((name) => ci.jobs[name].steps).filter(
      (step) => expectedCondition(step) === HEAVY,
    ),
  ]) {
    assert.equal(
      step.if,
      CACHE_RESTORE.includes(step.name) ? HEAVY_GUARDED : HEAVY,
      step.name,
    );
  }
  assert.equal(
    policy.conditions.includes("steps.scope.outputs.heavy == 'yes'"),
    false,
  );
});

test("판정 스크립트는 전체 검사일 때 출력을 쓰지 않아 무거운 단계가 돈다", () => {
  const { directory, base } = makeRepository();
  write(directory, "crates/domain/src/lib.rs", "pub fn two() {}\n");
  gitIn(directory, ["add", "-A"]);
  gitIn(directory, ["commit", "--quiet", "-m", "code"]);
  const code = gitIn(directory, ["rev-parse", "HEAD"]);
  const outputs = (text) =>
    Object.fromEntries(
      text
        .split("\n")
        .filter((line) => line !== "")
        .map((line) => line.split("=")),
    );
  const full = runScope(directory, code);
  assert.match(full.stdout, /heavy=yes/u);
  assert.deepEqual(outputs(full.output), {});
  assert.equal(heavyStepRuns(outputs(full.output)), true);
  assert.equal(
    heavyStepRuns(outputs(runScope(directory, base, "refs/heads/x").output)),
    true,
  );

  gitIn(directory, ["reset", "--quiet", "--hard", base]);
  write(directory, APPROVALS_FILE, "approvals = [1]\n");
  gitIn(directory, ["commit", "--quiet", "-am", "approve"]);
  const approval = gitIn(directory, ["rev-parse", "HEAD"]);
  const fast = outputs(runScope(directory, approval).output);
  assert.deepEqual(fast, { heavy: "no" });
  assert.equal(heavyStepRuns(fast), false);
});

const repositoryFindingsWith = (workflow) => {
  const root = mkdtempSync(join(realpathSync(tmpdir()), "workflow-policy-"));
  cpSync(join(repoRoot, ".github"), join(root, ".github"), {
    recursive: true,
  });
  writeFileSync(
    join(root, CI_PATH),
    `${JSON.stringify(workflow, undefined, 2)}\n`,
  );
  return repositoryFindings(root, policy, toolSpec).filter(
    (item) => item.path === CI_PATH,
  );
};

test("macos-branch 작업이 ci.yml에 다시 생기면 워크플로 정책이 거부한다", () => {
  assert.deepEqual(repositoryFindingsWith(ci), []);
  const renamed = structuredClone(ci);
  renamed.jobs = Object.fromEntries(
    Object.entries(ci.jobs).map(([name, job]) => [
      name === "linux" ? "macos-branch" : name,
      job,
    ]),
  );
  const added = structuredClone(ci);
  added.jobs["macos-branch"] = structuredClone(gate.jobs["merge-gate"]);
  const onlyBranch = structuredClone(renamed);
  delete onlyBranch.jobs.macos;
  delete onlyBranch.concurrency;
  onlyBranch.on.push.branches = ["**"];
  for (const workflow of [renamed, added, onlyBranch]) {
    assert.notDeepEqual(repositoryFindingsWith(workflow), []);
  }
});

test("master macOS 작업은 승인 기록만 바꾼 단일 부모 전진 푸시에서만 무거운 단계와 캐시 저장을 건너뛴다", () => {
  const masterEvent = {
    name: "push",
    ref: MASTER_REF,
    before: MASTER,
    sha: SHA,
  };
  assert.equal(masterMacosScopeFor(masterEvent, fakeRepository()).heavy, "no");
  const heavy = (candidate, repository = fakeRepository()) =>
    assert.equal(masterMacosScopeFor(candidate, repository).heavy, "yes");
  heavy({ ...masterEvent, name: "pull_request" });
  heavy({ ...masterEvent, ref: "refs/heads/merge/approve-H-99" });
  heavy({ ...masterEvent, before: "0".repeat(40) });
  heavy({ ...masterEvent, before: "short" });
  heavy({ ...masterEvent, sha: "short" });
  heavy(masterEvent, fakeRepository({ head: () => OTHER }));
  heavy(masterEvent, fakeRepository({ parents: () => [MASTER, OTHER] }));
  heavy(masterEvent, fakeRepository({ parents: () => [OTHER] }));
  heavy(masterEvent, fakeRepository({ changes: () => [] }));
  heavy(
    masterEvent,
    fakeRepository({
      changes: () => [change(APPROVALS_FILE), change("Cargo.toml")],
    }),
  );
  heavy(
    masterEvent,
    fakeRepository({
      changes: () => [change("harness/test-diff/bundles/H-1.toml", "D")],
    }),
  );
  heavy(
    masterEvent,
    fakeRepository({
      changes: () => [change(APPROVALS_FILE, "M", "120000")],
    }),
  );
  const macosSteps = ci.jobs.macos.steps;
  assert.deepEqual(macosSteps[2], {
    name: "scope",
    id: "scope",
    run: "node harness/ci/approval-scope.mjs --master-macos",
    env: {
      EVENT_NAME: "${{ github.event_name }}",
      REF: "${{ github.ref }}",
      BEFORE: "${{ github.event.before }}",
      SHA: "${{ github.sha }}",
    },
  });
  const masterCachePruneCondition =
    "(success() || failure()) && github.event_name == 'push' && github.ref == 'refs/heads/master' && steps.scope.outputs.heavy != 'no'";
  const masterCacheSaveCondition = `${masterCachePruneCondition} && steps.cache-prune.outputs.ready == 'yes'`;
  for (const step of macosSteps.slice(3)) {
    const expected = CACHE_RESTORE.includes(step.name)
      ? HEAVY_GUARDED
      : step.name === "build cache prune"
        ? masterCachePruneCondition
        : step.name === "build cache save"
          ? masterCacheSaveCondition
          : HEAVY;
    assert.equal(step.if, expected, step.name);
  }
  const { directory, base } = makeRepository();
  write(directory, "harness/test-diff/bundles/H-99.toml", 'task = "H-99"\n');
  gitIn(directory, ["add", "-A"]);
  gitIn(directory, ["commit", "--quiet", "-m", "approve"]);
  const approval = gitIn(directory, ["rev-parse", "HEAD"]);
  const runMasterScope = (before, sha, args = ["--master-macos"]) => {
    const output = join(directory, ".git", "master-scope-output");
    writeFileSync(output, "");
    const result = spawnSync(
      process.execPath,
      [join(repoRoot, "harness/ci/approval-scope.mjs"), ...args],
      {
        cwd: directory,
        encoding: "utf8",
        env: childEnvironment({
          EVENT_NAME: "push",
          REF: MASTER_REF,
          BEFORE: before,
          SHA: sha,
          GITHUB_OUTPUT: output,
        }),
      },
    );
    return { status: result.status, output: readFileSync(output, "utf8") };
  };
  assert.deepEqual(runMasterScope(base, approval), {
    status: 0,
    output: "heavy=no\n",
  });
  assert.equal(runMasterScope(base, approval, ["--unknown"]).status, 2);
  write(directory, "crates/domain/src/lib.rs", "pub fn two() {}\n");
  gitIn(directory, ["add", "-A"]);
  gitIn(directory, ["commit", "--quiet", "-m", "code"]);
  const code = gitIn(directory, ["rev-parse", "HEAD"]);
  assert.deepEqual(runMasterScope(approval, code), { status: 0, output: "" });
  assert.deepEqual(runMasterScope(base, code), { status: 0, output: "" });
});

test("merge-gate 집계는 merge-gate-scope가 heavy=no로 성공한 경우에만 macOS 작업들의 skipped를 허용하고 나머지는 닫힌 실패한다", () => {
  const expected = [...GATE_NEEDS].sort();
  assert.deepEqual(GATE_APPROVAL_SKIPPED_JOBS, ["merge-gate-macos"]);
  const scopePolicy = {
    scopeJob: GATE_SCOPE_JOB,
    approvalSkippedJobs: GATE_APPROVAL_SKIPPED_JOBS,
  };
  const heavyOk = { result: "success", outputs: { checked: "yes" } };
  const approvalOk = {
    result: "success",
    outputs: { checked: "yes", heavy: "no" },
  };
  const makeNeeds = (base, overrides = {}) =>
    Object.fromEntries(
      GATE_NEEDS.map((name) => [name, overrides[name] ?? base]),
    );
  const bothSkipped = Object.fromEntries(
    GATE_APPROVAL_SKIPPED_JOBS.map((name) => [
      name,
      { result: "skipped", outputs: {} },
    ]),
  );

  assert.deepEqual(partProblems(makeNeeds(heavyOk), expected, scopePolicy), []);
  assert.deepEqual(
    partProblems(makeNeeds(approvalOk, bothSkipped), expected, scopePolicy),
    [],
  );
  assert.deepEqual(
    partProblems(
      makeNeeds(
        approvalOk,
        Object.fromEntries(
          GATE_APPROVAL_SKIPPED_JOBS.map((name) => [
            name,
            { result: "skipped" },
          ]),
        ),
      ),
      expected,
      scopePolicy,
    ),
    [],
  );
  assert.deepEqual(
    partProblems(makeNeeds(approvalOk), expected, scopePolicy),
    [],
  );

  for (const heavyValue of [undefined, "", "yes", "NO", "no ", "true", null]) {
    const scopeOutputs =
      heavyValue === undefined
        ? { checked: "yes" }
        : { checked: "yes", heavy: heavyValue };
    assert.notDeepEqual(
      partProblems(
        makeNeeds(heavyOk, {
          [GATE_SCOPE_JOB]: { result: "success", outputs: scopeOutputs },
          ...bothSkipped,
        }),
        expected,
        scopePolicy,
      ),
      [],
      `heavy=${String(heavyValue)}`,
    );
  }
  for (const scopeResult of [
    "failure",
    "cancelled",
    "skipped",
    "",
    undefined,
  ]) {
    assert.notDeepEqual(
      partProblems(
        makeNeeds(approvalOk, {
          [GATE_SCOPE_JOB]: {
            result: scopeResult,
            outputs: { checked: "yes", heavy: "no" },
          },
          ...bothSkipped,
        }),
        expected,
        scopePolicy,
      ),
      [],
      `scopeResult=${String(scopeResult)}`,
    );
  }
  for (const checkedValue of [undefined, "", "no"]) {
    assert.notDeepEqual(
      partProblems(
        makeNeeds(approvalOk, {
          [GATE_SCOPE_JOB]: {
            result: "success",
            outputs: { checked: checkedValue, heavy: "no" },
          },
          ...bothSkipped,
        }),
        expected,
        scopePolicy,
      ),
      [],
      `scopeChecked=${String(checkedValue)}`,
    );
  }
  assert.notDeepEqual(
    partProblems(
      makeNeeds(approvalOk, {
        ...bothSkipped,
        "merge-gate-static": heavyOk,
      }),
      expected,
      scopePolicy,
    ),
    [],
  );
  for (const otherJob of [
    "merge-gate-static",
    "merge-gate-test-diff",
    GATE_SCOPE_JOB,
  ]) {
    assert.notDeepEqual(
      partProblems(
        makeNeeds(approvalOk, {
          [otherJob]: { result: "skipped", outputs: {} },
        }),
        expected,
        scopePolicy,
      ),
      [],
      otherJob,
    );
  }
  for (const macosJob of GATE_APPROVAL_SKIPPED_JOBS) {
    for (const badMacos of [
      { result: "cancelled", outputs: {} },
      { result: "failure", outputs: {} },
      { result: "skipped", outputs: { heavy: "yes" } },
      { result: "skipped", outputs: { checked: "yes" } },
      { result: "skipped", outputs: { heavy: "no" } },
    ]) {
      assert.notDeepEqual(
        partProblems(
          makeNeeds(approvalOk, { ...bothSkipped, [macosJob]: badMacos }),
          expected,
          scopePolicy,
        ),
        [],
        `${macosJob}: ${JSON.stringify(badMacos)}`,
      );
    }
    const missingMacos = makeNeeds(approvalOk);
    delete missingMacos[macosJob];
    assert.notDeepEqual(
      partProblems(missingMacos, expected, scopePolicy),
      [],
      macosJob,
    );
  }

  const missingScope = makeNeeds(approvalOk, bothSkipped);
  delete missingScope[GATE_SCOPE_JOB];
  assert.notDeepEqual(partProblems(missingScope, expected, scopePolicy), []);

  const linuxParts = [...LINUX_PARTS].sort();
  const linuxApproval = Object.fromEntries(
    LINUX_PARTS.map((name) => [name, approvalOk]),
  );
  linuxApproval["linux-static"] = { result: "skipped", outputs: {} };
  assert.notDeepEqual(partProblems(linuxApproval, linuxParts), []);
});
