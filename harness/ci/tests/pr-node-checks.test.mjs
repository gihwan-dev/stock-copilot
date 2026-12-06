import { strict as assert } from "node:assert";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { readPolicy, workflowFindings } from "../workflow-policy/check.mjs";
import {
  GATE_PARTS,
  LINUX_PARTS,
  PR_APP_LINUX_JOBS,
  PR_EVENT_CONDITION,
  PR_PARTS,
} from "../split-jobs.mjs";
import { installActionSpec, readTools } from "../tools.mjs";
import { repoRoot } from "./signature-repo.mjs";

const CI_PATH = ".github/workflows/ci.yml";
const readJson = (path) =>
  JSON.parse(readFileSync(join(repoRoot, path), "utf8"));
const ci = readJson(CI_PATH);
const gate = readJson(".github/workflows/merge-gate.yml");
const SETUP = [
  "checkout",
  "node",
  "pnpm",
  "tools",
  "lefthook",
  "hooks",
  "range",
  "branch checkout",
];
const GATE_ONLY = [
  "scope",
  "build cache guard",
  "build cache",
  "build cache times",
  "cargo-mutants",
  "fetch",
  "advisory db",
  "checked",
];
const withoutCondition = ({ if: _condition, ...step }) => step;

test("PR 작업은 merge-gate의 ubuntu 작업마다 하나씩 있고 같은 just 레시피를 같은 인자로 돈다", () => {
  const ubuntuGate = GATE_PARTS.filter(
    (name) => gate.jobs[name]["runs-on"] !== "macos-15",
  );
  assert.deepEqual(Object.values(PR_PARTS).sort(), [...ubuntuGate].sort());
  assert.deepEqual(
    Object.keys(PR_PARTS).filter((name) => name.startsWith("pr-app-linux-")),
    PR_APP_LINUX_JOBS,
  );
  for (const [name, source] of Object.entries(PR_PARTS)) {
    const job = ci.jobs[name];
    const origin = gate.jobs[source];
    assert.ok(job !== undefined, name);
    assert.equal(job.if, PR_EVENT_CONDITION, name);
    assert.equal(job["runs-on"], origin["runs-on"], name);
    assert.equal(job.permissions, undefined, name);
    assert.equal(job.needs, undefined, name);
    assert.equal(job["timeout-minutes"], origin["timeout-minutes"], name);
    const originNames = origin.steps.map((step) => step.name);
    assert.deepEqual(
      originNames.filter((step) => GATE_ONLY.includes(step)).sort(),
      [...GATE_ONLY].sort(),
      source,
    );
    assert.deepEqual(
      originNames.filter((step) => !GATE_ONLY.includes(step)),
      job.steps.map((step) => step.name),
      source,
    );
    const main = origin.steps.at(-2);
    assert.ok(main.name.startsWith("just check-gate "), source);
    assert.deepEqual(job.steps.at(-1), withoutCondition(main), name);
    assert.deepEqual(
      job.steps.slice(0, -1).map((step) => step.name),
      SETUP,
      name,
    );
    for (const step of job.steps.slice(0, -1))
      assert.deepEqual(
        step,
        withoutCondition(origin.steps.find((item) => item.name === step.name)),
        `${name}: ${step.name}`,
      );
    assert.ok(
      job.steps.every((step) => !String(step.uses ?? "").includes("cache")),
      name,
    );
  }
});

test("PR 작업은 필수 검사 linux 집계 밖에 있고 macOS 러너를 쓰지 않는다", () => {
  const prJobs = Object.keys(ci.jobs).filter((name) => name.startsWith("pr-"));
  assert.deepEqual(prJobs.sort(), Object.keys(PR_PARTS).sort());
  for (const name of prJobs) {
    assert.ok(!LINUX_PARTS.includes(name), name);
    assert.ok(!ci.jobs.linux.needs.includes(name), name);
    assert.equal(ci.jobs[name]["runs-on"], "ubuntu-24.04-arm", name);
  }
  assert.ok(!Object.values(PR_PARTS).includes("merge-gate-hooks"));
});

test("워크플로 정책은 PR 이벤트 조건을 PR 작업에만 허용한다", () => {
  const policy = readPolicy(repoRoot);
  assert.ok(!policy.conditions.includes(PR_EVENT_CONDITION));
  assert.deepEqual(
    policy.jobConditions,
    Object.fromEntries(
      Object.keys(PR_PARTS).map((name) => [
        `${CI_PATH}#${name}`,
        PR_EVENT_CONDITION,
      ]),
    ),
  );
  assert.deepEqual(
    workflowFindings(
      CI_PATH,
      `${JSON.stringify(ci, undefined, 2)}\n`,
      policy,
      installActionSpec(readTools(repoRoot)),
    ),
    [],
  );
  const unknown = structuredClone(ci);
  unknown.jobs["pr-static"].if = "github.event_name == 'pull_request_target'";
  assert.deepEqual(
    workflowFindings(
      CI_PATH,
      `${JSON.stringify(unknown, undefined, 2)}\n`,
      policy,
      installActionSpec(readTools(repoRoot)),
    ),
    ["condition:pr-static"],
  );
  const elsewhere = structuredClone(ci);
  elsewhere.jobs.macos.if = PR_EVENT_CONDITION;
  elsewhere.jobs["linux-static"].if = PR_EVENT_CONDITION;
  elsewhere.jobs["pr-static"].steps[0].if = PR_EVENT_CONDITION;
  assert.deepEqual(
    workflowFindings(
      CI_PATH,
      `${JSON.stringify(elsewhere, undefined, 2)}\n`,
      policy,
      installActionSpec(readTools(repoRoot)),
    ),
    ["condition:linux-static", "condition:macos", "condition:pr-static"],
  );
});
