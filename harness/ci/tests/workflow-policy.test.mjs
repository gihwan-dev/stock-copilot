import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import {
  cpSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import {
  LINUX_COVERAGE_JOBS,
  LINUX_TEST_JOBS,
  LINUX_XTASK_JOBS,
} from "../split-jobs.mjs";
import { installActionSpec, readTools } from "../tools.mjs";
import {
  POLICY_FILE,
  RULES,
  readPolicy,
  repositoryFindings,
  workflowFindings,
} from "../workflow-policy/check.mjs";
import { childEnvironment, repoRoot, scratch } from "./signature-repo.mjs";

const CASES_FILE = "harness/ci/workflow-policy/cases.json";

const policy = readPolicy(repoRoot);

const toolSpec = installActionSpec(readTools(repoRoot));

const cases = JSON.parse(
  readFileSync(join(repoRoot, CASES_FILE), "utf8"),
).cases;

const caseResults = (candidate) =>
  cases.map((entry) => ({
    name: entry.name,
    rules: workflowFindings(
      entry.path,
      readFileSync(join(repoRoot, entry.example), "utf8"),
      candidate,
      toolSpec,
    ),
  }));

const matchesCases = (candidate) =>
  caseResults(candidate).every(
    (result, index) =>
      JSON.stringify(result.rules) === JSON.stringify(cases[index].rules),
  );

test("every workflow policy case reports exactly its rules", () => {
  caseResults(policy).forEach((result, index) =>
    assert.deepEqual(result.rules, cases[index].rules, result.name),
  );
});

test("every workflow policy rule has a case or a repository example", () => {
  const seen = new Set(
    cases.flatMap((entry) => entry.rules.map((rule) => rule.split(":")[0])),
  );
  assert.deepEqual(
    RULES.filter(
      (rule) =>
        !seen.has(rule) &&
        !["unlisted-file", "missing-file", "expected"].includes(rule),
    ),
    [],
  );
});

test("the repository workflows pass the policy", () => {
  assert.deepEqual(repositoryFindings(repoRoot, policy, toolSpec), []);
});

test("the policy is an allowlist that pins the reviewed actions and grants issue writes only to the notify jobs", () => {
  assert.deepEqual(policy.permissions, { contents: "read" });
  const cacheReaders = [
    ...[
      "linux-static",
      "linux-arch",
      ...LINUX_TEST_JOBS,
      ...LINUX_XTASK_JOBS,
      ...LINUX_COVERAGE_JOBS,
      "master-static",
      "macos",
    ].map((name) => `.github/workflows/ci.yml#${name}`),
    ...["merge-gate-static", "merge-gate-test-diff", "merge-gate-macos"].map(
      (name) => `.github/workflows/merge-gate.yml#${name}`,
    ),
  ];
  assert.deepEqual(policy.jobPermissions, {
    ...Object.fromEntries(
      cacheReaders.map((key) => [key, { contents: "read", actions: "read" }]),
    ),
    ".github/workflows/ci.yml#diff-mutants-verdict": {
      contents: "read",
      actions: "read",
    },
    ".github/workflows/ci.yml#notify": { issues: "write" },
    ".github/workflows/nightly.yml#notify": { issues: "write" },
    ".github/workflows/nightly.yml#daily-plan": {
      contents: "read",
      actions: "read",
    },
    ".github/workflows/nightly.yml#notify-mutants": { issues: "write" },
    ".github/workflows/signatures.yml#notify": { issues: "write" },
    ".github/workflows/signatures.yml#signatures": {
      contents: "read",
      actions: "read",
    },
  });
  assert.deepEqual(Object.keys(policy.events).sort(), [
    "pull_request",
    "push",
    "schedule",
    "workflow_dispatch",
  ]);
  assert.deepEqual(policy.topKeys, ["name", "on", "permissions", "jobs"]);
  assert.deepEqual(policy.stepKeys, [
    "name",
    "id",
    "uses",
    "with",
    "run",
    "env",
    "if",
    "timeout-minutes",
  ]);
  Object.values(policy.actions).forEach((action) =>
    assert.match(action.sha, /^[0-9a-f]{40}$/u),
  );
  policy.commands.forEach((command) =>
    assert.match(
      command,
      /^(node (base-tools\/)?harness\/ci\/|just |lefthook install$|corepack enable$|echo '(서명 검사 비활성|알림 없음)|set -euo pipefail\ngh api "repos\/\$GITHUB_REPOSITORY\/actions\/workflows\/signatures\.yml\/runs)/u,
      command,
    ),
  );
  [...policy.expressions, ...policy.conditions].forEach((text) =>
    assert.doesNotMatch(
      text.replaceAll("inputs.mode", "mutation-mode"),
      /secrets|github\.event\.(head_commit|pull_request\.(title|body))|inputs\./u,
    ),
  );
});

const variants = (value, path = []) => {
  if (Array.isArray(value)) {
    return value.flatMap((item, index) => [
      {
        name: `${path.join(".")}[${index}]`,
        replace: value.filter((_, other) => other !== index),
        path,
      },
      ...variants(item, [...path, index]),
    ]);
  }
  if (typeof value === "object" && value !== null) {
    return Object.entries(value).flatMap(([key, item]) => [
      {
        name: [...path, key].join("."),
        replace: Object.fromEntries(
          Object.entries(value).filter(([other]) => other !== key),
        ),
        path,
      },
      ...variants(item, [...path, key]),
    ]);
  }
  return [];
};

const withReplaced = (document, path, replacement) => {
  if (path.length === 0) {
    return replacement;
  }
  const [head, ...rest] = path;
  const copy = Array.isArray(document) ? [...document] : { ...document };
  copy[head] = withReplaced(document[head], rest, replacement);
  return copy;
};

test("removing any element of the workflow policy breaks the repository or a case", () => {
  const surviving = variants(policy)
    .map((variant) => ({
      name: variant.name,
      candidate: withReplaced(policy, variant.path, variant.replace),
    }))
    .filter(({ candidate }) => {
      try {
        return (
          repositoryFindings(repoRoot, candidate, toolSpec).length === 0 &&
          matchesCases(candidate)
        );
      } catch {
        return false;
      }
    })
    .map(({ name }) => name);
  assert.deepEqual(surviving, []);
});

test("an unlisted file under .github and a missing workflow fail the repository check", () => {
  const directory = scratch("workflow-policy-");
  try {
    cpSync(join(repoRoot, ".github"), join(directory, ".github"), {
      recursive: true,
    });
    mkdirSync(join(directory, "harness"), { recursive: true });
    writeFileSync(join(directory, ".github", "dependabot.yml"), "version: 2\n");
    rmSync(join(directory, ".github", "workflows", "nightly.yml"));
    assert.deepEqual(repositoryFindings(directory, policy, toolSpec), [
      { path: ".github/dependabot.yml", rule: "unlisted-file" },
      { path: ".github/workflows/nightly.yml", rule: "missing-file" },
    ]);
    const finished = spawnSync(
      "node",
      ["harness/ci/workflow-policy/check.mjs", directory],
      { cwd: repoRoot, encoding: "utf8", env: childEnvironment() },
    );
    assert.equal(finished.status, 1);
    assert.match(
      finished.stdout,
      /FAIL \.github\/dependabot\.yml: workflow:unlisted-file/u,
    );
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("the policy file is the one the check reads", () => {
  assert.equal(POLICY_FILE, "harness/ci/workflow-policy/policy.json");
});

const writtenVariant = (path, change) => {
  const directory = scratch("workflow-variant-");
  cpSync(join(repoRoot, ".github"), join(directory, ".github"), {
    recursive: true,
  });
  const workflow = JSON.parse(readFileSync(join(directory, path), "utf8"));
  change(workflow);
  writeFileSync(
    join(directory, path),
    `${JSON.stringify(workflow, undefined, 2)}\n`,
  );
  try {
    return repositoryFindings(directory, policy, toolSpec)
      .filter((item) => item.path === path)
      .map((item) => item.rule);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
};

test("every workflow file must equal the protected expectation exactly", () => {
  const signatures = ".github/workflows/signatures.yml";
  const ci = ".github/workflows/ci.yml";
  const job = (workflow) => workflow.jobs.signatures.steps;
  [
    [
      signatures,
      (w) => {
        job(w)[4].env.HEAD = "0".repeat(40);
      },
    ],
    [
      signatures,
      (w) => {
        job(w)[4].env.OWNER = "someone-else";
      },
    ],
    [
      signatures,
      (w) => {
        [job(w)[4].if, job(w)[5].if] = [job(w)[5].if, job(w)[4].if];
      },
    ],
    [
      signatures,
      (w) => {
        delete w.jobs.signatures;
        w.jobs.notify.needs = [];
      },
    ],
    [
      signatures,
      (w) => {
        job(w)[0].with.path = "base-tools";
      },
    ],
    [
      signatures,
      (w) => {
        w.jobs.signatures.steps = [job(w)[5]];
      },
    ],
    [
      ci,
      (w) => {
        w.jobs.linux.steps = [{ name: "pnpm", run: "corepack enable" }];
      },
    ],
  ].forEach(([path, change], index) =>
    assert.ok(
      writtenVariant(path, change).includes("expected"),
      `variant ${index}`,
    ),
  );
  assert.deepEqual(
    writtenVariant(ci, () => undefined),
    [],
  );
});

test("linuxSaveTrusted rejects injecting CHECK_OUTCOME env into a Linux build cache prune step", () => {
  const ciPath = ".github/workflows/ci.yml";
  const workflow = JSON.parse(readFileSync(join(repoRoot, ciPath), "utf8"));
  const saveIndex = workflow.jobs["linux-static"].steps.findIndex((step) =>
    String(step.uses ?? "").startsWith("actions/cache/save@"),
  );
  assert.ok(saveIndex > 0);
  workflow.jobs["linux-static"].steps[saveIndex - 1].env = {
    CHECK_OUTCOME: "${{ steps.check.outcome }}",
  };
  const found = workflowFindings(
    ciPath,
    `${JSON.stringify(workflow, undefined, 2)}\n`,
    policy,
    toolSpec,
  );
  assert.ok(
    found.includes("cache:linux-static"),
    `expected cache:linux-static in ${JSON.stringify(found)}`,
  );
});

test("cache trust checks reject cross-wired step output references in restore and save keys", () => {
  const ciPath = ".github/workflows/ci.yml";
  const baseWorkflow = JSON.parse(readFileSync(join(repoRoot, ciPath), "utf8"));

  const restoreSwapped = structuredClone(baseWorkflow);
  const restoreStep = restoreSwapped.jobs["linux-static"].steps.find((step) =>
    String(step.uses ?? "").startsWith("actions/cache/restore@"),
  );
  restoreStep.with.key = restoreStep.with.key.replace(
    "steps.cache-guard.outputs.",
    "steps.cache-prune.outputs.",
  );
  assert.ok(
    workflowFindings(
      ciPath,
      `${JSON.stringify(restoreSwapped, undefined, 2)}\n`,
      policy,
      toolSpec,
    ).includes("cache:linux-static"),
  );

  const linuxSaveSwapped = structuredClone(baseWorkflow);
  const linuxSaveStep = linuxSaveSwapped.jobs["linux-static"].steps.find(
    (step) => String(step.uses ?? "").startsWith("actions/cache/save@"),
  );
  linuxSaveStep.with.key = linuxSaveStep.with.key.replace(
    "steps.cache-prune.outputs.",
    "steps.cache-guard.outputs.",
  );
  assert.ok(
    workflowFindings(
      ciPath,
      `${JSON.stringify(linuxSaveSwapped, undefined, 2)}\n`,
      policy,
      toolSpec,
    ).includes("cache:linux-static"),
  );

  const macosSaveSwapped = structuredClone(baseWorkflow);
  const macosSaveStep = macosSaveSwapped.jobs.macos.steps.find((step) =>
    String(step.uses ?? "").startsWith("actions/cache/save@"),
  );
  macosSaveStep.with.key = macosSaveStep.with.key.replace(
    "steps.cache-prune.outputs.",
    "steps.cache-guard.outputs.",
  );
  assert.ok(
    workflowFindings(
      ciPath,
      `${JSON.stringify(macosSaveSwapped, undefined, 2)}\n`,
      policy,
      toolSpec,
    ).includes("cache:macos"),
  );
});
