import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { dumpJustfile } from "../../check-list/list.mjs";
import { PARTS, partProblems } from "../merge-gate-verdict.mjs";
import { WORKFLOWS } from "../remote-check.mjs";
import { installActionSpec, readTools } from "../tools.mjs";
import { readPolicy, workflowFindings } from "../workflow-policy/check.mjs";
import { repoRoot } from "./signature-repo.mjs";

const GATE_PATH = ".github/workflows/merge-gate.yml";
const SPLIT = ["merge-gate-ts", "merge-gate-rust"];
const gate = JSON.parse(readFileSync(join(repoRoot, GATE_PATH), "utf8"));
const recipes = dumpJustfile(join(repoRoot, "justfile")).recipes;
const policy = readPolicy(repoRoot);
const toolSpec = installActionSpec(readTools(repoRoot));
const findings = (workflow) =>
  workflowFindings(
    GATE_PATH,
    `${JSON.stringify(workflow, undefined, 2)}\n`,
    policy,
    toolSpec,
  );
const names = (recipe) =>
  recipe.dependencies.map((dependency) => dependency.recipe);

test("나눈 두 검사는 합쳐서 전체 검사와 같은 단계를 돈다", () => {
  const audited = recipes["check-audited"];
  const rust = recipes["check-rust"];
  const body = recipes["check-rust-body"];
  assert.deepEqual(names(audited), [
    "check-node",
    "require-base",
    "check-ts",
    "check-rust-body",
  ]);
  assert.deepEqual(names(rust), [
    "check-node",
    "require-base",
    "check-rust-setup",
    "check-rust-body",
  ]);
  for (const recipe of [audited, rust]) {
    assert.deepEqual(recipe.body, []);
    assert.deepEqual(recipe.attributes, []);
  }
  assert.deepEqual(names(body), ["check-node", "require-base"]);
  assert.deepEqual(body.attributes, [
    { env: ["STOCK_COPILOT_PROPTEST_CASES", "4096"] },
  ]);
  assert.ok(body.body.length > 0);
  assert.deepEqual(names(recipes["check-rust-setup"]), [
    "check-node",
    "check-pnpm",
  ]);
  assert.deepEqual(recipes["check-rust-setup"].body, [
    ["pnpm install --frozen-lockfile --ignore-scripts"],
    ["pnpm -C apps/desktop exec vite build"],
  ]);
  for (const [entry, target] of [
    ["check-gate-ts", "check-ts"],
    ["check-gate-rust", "check-rust"],
  ]) {
    assert.deepEqual(names(recipes[entry]), names(recipes.check), entry);
    assert.deepEqual(
      JSON.stringify(recipes[entry].body),
      JSON.stringify(recipes.check.body).replace(
        '" check-audited"',
        `" ${target}"`,
      ),
      entry,
    );
    assert.deepEqual(recipes[entry].attributes, recipes.check.attributes);
  }
});

test("merge-gate.yml은 나눈 macOS 작업을 동시에 돌리고 merge-gate가 모두를 닫힌 방식으로 모은다", () => {
  assert.deepEqual(Object.keys(gate.jobs), [...SPLIT, "merge-gate"]);
  const [ts, rust] = SPLIT.map((name) => gate.jobs[name]);
  for (const [name, job, recipe] of [
    ["merge-gate-ts", ts, "check-gate-ts"],
    ["merge-gate-rust", rust, "check-gate-rust"],
  ]) {
    assert.equal(job["runs-on"], "macos-15", name);
    assert.equal(job.needs, undefined, name);
    assert.equal(job.if, undefined, name);
    const steps = job.steps.map((step) => step.name);
    assert.deepEqual(steps.slice(-2), [`just ${recipe}`, "checked"]);
    assert.ok(
      steps.indexOf("branch checkout") < steps.indexOf(`just ${recipe}`),
    );
    assert.equal(job.steps.at(-2).run, `just base="$BASE" ${recipe}`);
    assert.equal(
      job.steps.at(-1).run,
      "node harness/ci/merge-gate-verdict.mjs checked",
    );
    assert.equal(job.steps.at(-1).if, undefined);
    assert.deepEqual(job.outputs, {
      heavy: "${{ steps.scope.outputs.heavy }}",
      checked: "${{ steps.checked.outputs.checked }}",
    });
  }
  const strip = (job) =>
    JSON.stringify(job.steps.slice(0, -2).concat(job.steps.at(-1)));
  assert.equal(strip(ts), strip(rust));
  const verdict = gate.jobs["merge-gate"];
  assert.deepEqual(verdict.needs, SPLIT);
  assert.equal(verdict.if, "always()");
  assert.equal(
    verdict.steps.at(-1).run,
    "node harness/ci/merge-gate-verdict.mjs verdict",
  );
  assert.deepEqual(
    verdict.steps.at(-1).env,
    Object.fromEntries(
      PARTS.flatMap(({ job, prefix }) => [
        [`${prefix}_RESULT`, `\${{ needs.${job}.result }}`],
        [`${prefix}_CHECKED`, `\${{ needs.${job}.outputs.checked }}`],
        [`${prefix}_HEAVY`, `\${{ needs.${job}.outputs.heavy }}`],
      ]),
    ),
  );
  assert.deepEqual(
    WORKFLOWS.find((workflow) => workflow.file === "merge-gate.yml").jobs,
    [...SPLIT, "merge-gate"],
  );
});

test("워크플로 정책은 merge-gate가 나눈 작업을 빠뜨리거나 always() 없이 도는 것을 거부한다", () => {
  assert.deepEqual(findings(gate), []);
  const missing = structuredClone(gate);
  missing.jobs["merge-gate"].needs = ["merge-gate-ts"];
  assert.ok(findings(missing).includes("needs:merge-gate-verdict"));
  const conditional = structuredClone(gate);
  conditional.jobs["merge-gate"].if = "success()";
  assert.ok(findings(conditional).includes("condition:merge-gate"));
  const dropped = structuredClone(gate);
  delete dropped.jobs["merge-gate"].if;
  assert.ok(findings(dropped).includes("needs:merge-gate-verdict"));
  const extra = structuredClone(gate);
  extra.jobs["merge-gate-extra"] = structuredClone(gate.jobs["merge-gate-ts"]);
  assert.ok(findings(extra).includes("needs:merge-gate-verdict"));
  const elsewhere = structuredClone(gate);
  elsewhere.jobs["merge-gate-ts"].if = "always()";
  assert.ok(findings(elsewhere).includes("condition:merge-gate-ts"));
});

const passing = {
  TS_RESULT: "success",
  RUST_RESULT: "success",
  TS_CHECKED: "yes",
  RUST_CHECKED: "yes",
};

test("merge-gate 판정은 두 작업이 모두 success이고 완료 출력이 있을 때만 통과한다", () => {
  assert.deepEqual(partProblems(passing), []);
  assert.deepEqual(
    partProblems({ ...passing, TS_HEAVY: "no", RUST_HEAVY: "no" }),
    [],
  );
  for (const result of ["failure", "cancelled", "skipped", "", undefined]) {
    for (const prefix of ["TS", "RUST"]) {
      assert.equal(
        partProblems({ ...passing, [`${prefix}_RESULT`]: result }).length,
        1,
        `${prefix} ${result}`,
      );
    }
  }
  for (const checked of ["", "no", undefined]) {
    assert.equal(partProblems({ ...passing, RUST_CHECKED: checked }).length, 1);
  }
  assert.equal(partProblems({ ...passing, TS_HEAVY: "no" }).length, 1);
  assert.equal(
    partProblems({ ...passing, TS_HEAVY: "yes", RUST_HEAVY: "yes" }).length,
    1,
  );
  assert.equal(partProblems({}).length, 4);
});

test("판정 스크립트는 실패를 종료 코드로 내고 완료 출력은 GITHUB_OUTPUT에만 쓴다", () => {
  const script = join(repoRoot, "harness/ci/merge-gate-verdict.mjs");
  const run = (mode, environment) =>
    spawnSync(process.execPath, [script, mode], {
      encoding: "utf8",
      env: { PATH: process.env.PATH, ...environment },
    });
  assert.equal(run("verdict", passing).status, 0);
  assert.equal(
    run("verdict", { ...passing, RUST_RESULT: "cancelled" }).status,
    1,
  );
  assert.equal(run("verdict", {}).status, 1);
  assert.equal(run("checked", {}).status, 1);
  assert.equal(run("other", passing).status, 1);
});
