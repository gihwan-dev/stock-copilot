import { strict as assert } from "node:assert";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const repoRoot = join(import.meta.dirname, "../../..");
const ci = JSON.parse(
  readFileSync(join(repoRoot, ".github/workflows/ci.yml"), "utf8"),
);
const policy = JSON.parse(
  readFileSync(
    join(repoRoot, "harness/ci/workflow-policy/policy.json"),
    "utf8",
  ),
);
const justfile = readFileSync(join(repoRoot, "justfile"), "utf8");

const STEP = {
  name: "hook config and hashes",
  run: "just hook-config-check",
};

const recipe = (name) => {
  const lines = justfile.split("\n");
  const start = lines.findIndex((line) => line.startsWith(name + ":"));
  assert.notEqual(start, -1, name + " 레시피가 없다");
  const body = [];
  for (const line of lines.slice(start + 1)) {
    if (!line.startsWith("    ")) break;
    body.push(line.trim());
  }
  return { header: lines[start], body };
};

test("the PR linux job checks the Codex allowlist and protected file hashes", () => {
  assert.deepEqual(ci.on.pull_request, { branches: ["master"] });
  assert.equal(ci.jobs["linux-static"].if, undefined);
  assert.ok(ci.jobs.linux.needs.includes("linux-static"));
  const steps = ci.jobs["linux-static"].steps;
  const names = steps.map((step) => step.name);
  assert.deepEqual(
    Object.values(ci.jobs)
      .flatMap((job) => job.steps)
      .filter((step) => step.name === STEP.name),
    [STEP],
  );
  assert.ok(names.indexOf("advisory db") < names.indexOf(STEP.name));
  assert.ok(names.indexOf(STEP.name) < names.indexOf("linux clippy check"));
});

test("hook-config-check runs exactly the Codex config and hash checks on the pinned node", () => {
  const { header, body } = recipe("hook-config-check");
  assert.equal(header, "hook-config-check: check-node");
  assert.deepEqual(body, [
    "node harness/codex-hooks/config.mjs",
    "node harness/claude-hooks/hashes.mjs",
  ]);
  assert.ok(recipe("check-ts").body.includes(body[0]));
  assert.ok(recipe("check-ts").body.includes(body[1]));
});

test("workflow policy expects the new linux step and allows its command", () => {
  assert.ok(policy.commands.includes(STEP.run));
  assert.deepEqual(
    policy.expected[".github/workflows/ci.yml"].jobs["linux-static"].steps,
    ci.jobs["linux-static"].steps,
  );
});
