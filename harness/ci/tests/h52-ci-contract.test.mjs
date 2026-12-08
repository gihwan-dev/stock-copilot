import { strict as assert } from "node:assert";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { join } from "node:path";
import { repoRoot } from "./signature-repo.mjs";
import {
  GATE_APPROVAL_SKIPPED_JOBS,
  GATE_MACOS_SCOPE_CONDITION,
  GATE_NEEDS,
  GATE_PARTS,
  GATE_SCOPE_JOB,
} from "../split-jobs.mjs";

const ci = JSON.parse(
  readFileSync(join(repoRoot, ".github/workflows/ci.yml"), "utf8"),
);
const signatures = JSON.parse(
  readFileSync(join(repoRoot, ".github/workflows/signatures.yml"), "utf8"),
);
const gate = JSON.parse(
  readFileSync(join(repoRoot, ".github/workflows/merge-gate.yml"), "utf8"),
);

test("master와 merge/** 푸시는 macOS 전체 검사와 변경분 변이를 실행하고 서명 검사는 모든 푸시에서 실행한다", () => {
  assert.deepEqual(ci.on.push.branches, ["master", "merge/**"]);
  assert.deepEqual(signatures.on.push.branches, ["**"]);
  assert.deepEqual(gate.on, { push: { branches: ["merge/**"] } });
  assert.equal(ci.jobs.macos["timeout-minutes"], 180);
  assert.equal(gate.jobs[GATE_SCOPE_JOB]["runs-on"], "ubuntu-24.04-arm");
  assert.equal(gate.jobs[GATE_SCOPE_JOB]["timeout-minutes"], 10);
  assert.equal(gate.jobs[GATE_SCOPE_JOB].if, undefined);
  assert.equal(gate.jobs[GATE_SCOPE_JOB].needs, undefined);
  for (const name of GATE_PARTS) {
    const part = gate.jobs[name];
    const main = part.steps.at(-2);
    if (GATE_APPROVAL_SKIPPED_JOBS.includes(name)) {
      assert.deepEqual(part.needs, [GATE_SCOPE_JOB]);
      assert.equal(part.if, GATE_MACOS_SCOPE_CONDITION);
    } else {
      assert.equal(part.needs, undefined);
      assert.equal(part.if, undefined);
    }
    assert.equal(
      part["runs-on"],
      GATE_APPROVAL_SKIPPED_JOBS.includes(name)
        ? "macos-15"
        : name.startsWith("merge-gate-screen-") ||
            name === "merge-gate-hooks-linux-2"
          ? "ubuntu-24.04"
          : "ubuntu-24.04-arm",
    );
    assert.equal(part["timeout-minutes"], 60);
    assert.match(
      main.run,
      /^just base="\$BASE" (?:gate-static|gate-app-linux .+|check-gate .+)$/u,
    );
    assert.ok(
      part.steps.findIndex((step) => step.name === "branch checkout") <
        part.steps.indexOf(main),
    );
  }
  assert.deepEqual(gate.jobs["merge-gate"].needs, GATE_NEEDS);
  assert.equal(gate.jobs["merge-gate"].if, "always()");
  assert.equal(ci.jobs["diff-mutants-plan"].if, "github.event_name == 'push'");
  assert.ok(
    ci.jobs["diff-mutants-plan"].steps.some(
      (step) => step.run === "node harness/ci/diff-mutants-plan.mjs",
    ),
  );
  assert.equal(
    ci.jobs["diff-mutants-linux"].if,
    "github.event_name == 'push' && needs.diff-mutants-plan.outputs.run_linux == 'yes'",
  );
  assert.ok(
    ci.jobs["diff-mutants-linux"].steps.some(
      (step) =>
        step.run ===
        'node harness/ci/linux/offline.mjs just mutants-diff-platform-shard "$MUTATION_BASE" linux "$MUTATION_SHARD"',
    ),
  );
  assert.ok(
    ci.jobs["diff-mutants-linux"].steps.some(
      (step) => step.run === "node harness/ci/diff-mutants-shard.mjs summary",
    ),
  );
  assert.equal(
    ci.jobs["diff-mutants-macos"].if,
    "github.event_name == 'push' && needs.diff-mutants-plan.outputs.run_macos == 'yes'",
  );
  assert.ok(
    ci.jobs["diff-mutants-macos"].steps.some(
      (step) =>
        step.run ===
        'just mutants-diff-platform-shard "$MUTATION_BASE" macos "$MUTATION_SHARD"',
    ),
  );
  assert.ok(
    ci.jobs["diff-mutants-macos"].steps.some(
      (step) => step.run === "node harness/ci/diff-mutants-shard.mjs summary",
    ),
  );
  assert.equal(
    ci.jobs["diff-mutants-verdict"].if,
    "always() && github.event_name == 'push'",
  );
  assert.ok(
    ci.jobs["diff-mutants-verdict"].steps.some(
      (step) => step.run === "node harness/ci/diff-mutants-aggregate.mjs",
    ),
  );
});

test("nextest는 환경 변수가 제거되는 just 안에서도 동시에 네 개까지만 실행한다", () => {
  const config = readFileSync(join(repoRoot, ".config/nextest.toml"), "utf8");
  assert.match(config, /\[profile\.default\]\s*\ntest-threads = 4(?:\n|$)/u);
});
