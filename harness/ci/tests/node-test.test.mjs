import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../test-temp.mjs";
import {
  CONCURRENCY_VARIABLE,
  LOCAL_CONCURRENCY,
  UNLIMITED,
  concurrencyFlags,
  nodeTestArguments,
  runsInCi,
} from "../node-test.mjs";

const root = resolve(".");

const local = { flags: [`--test-concurrency=${LOCAL_CONCURRENCY}`] };

test("local node test runs are limited to four files at a time by default", () => {
  assert.equal(LOCAL_CONCURRENCY, "4");
  assert.deepEqual(concurrencyFlags({}), local);
  assert.deepEqual(concurrencyFlags({ [CONCURRENCY_VARIABLE]: "" }), local);
  assert.deepEqual(concurrencyFlags({ CI: "", GITHUB_ACTIONS: "" }), local);
  assert.deepEqual(concurrencyFlags({ CI: "false" }), local);
  assert.deepEqual(concurrencyFlags({ CI: "0" }), local);
});

test("CI keeps the node default concurrency", () => {
  for (const env of [
    { CI: "true" },
    { CI: "1" },
    { GITHUB_ACTIONS: "true" },
    { CI: "true", GITHUB_ACTIONS: "true" },
    { CI: "true", [CONCURRENCY_VARIABLE]: "" },
  ]) {
    assert.equal(runsInCi(env), true, JSON.stringify(env));
    assert.deepEqual(concurrencyFlags(env), { flags: [] }, JSON.stringify(env));
  }
  assert.equal(runsInCi({}), false);
});

test("the concurrency variable wins over the local default and CI", () => {
  for (const extra of [{}, { CI: "true", GITHUB_ACTIONS: "true" }]) {
    assert.deepEqual(
      concurrencyFlags({ ...extra, [CONCURRENCY_VARIABLE]: "2" }),
      { flags: ["--test-concurrency=2"] },
    );
    assert.deepEqual(
      concurrencyFlags({ ...extra, [CONCURRENCY_VARIABLE]: "16" }),
      { flags: ["--test-concurrency=16"] },
    );
    assert.deepEqual(
      concurrencyFlags({ ...extra, [CONCURRENCY_VARIABLE]: UNLIMITED }),
      { flags: [] },
    );
  }
});

test("the concurrency variable rejects values that are not a positive count or max", () => {
  for (const value of ["0", "-1", "04", "1.5", "four", " 4", "MAX", "1e2"]) {
    const found = concurrencyFlags({ [CONCURRENCY_VARIABLE]: value });
    assert.equal(found.flags, undefined, value);
    assert.match(found.problem, new RegExp(CONCURRENCY_VARIABLE, "u"), value);
  }
});

test("node test arguments put the concurrency flag right after --test", () => {
  assert.deepEqual(nodeTestArguments({}, ["a/*.test.mjs"]), {
    args: ["--test", "--test-concurrency=4", "a/*.test.mjs"],
  });
  assert.deepEqual(nodeTestArguments({ CI: "true" }, ["a/*.test.mjs"]), {
    args: ["--test", "a/*.test.mjs"],
  });
  assert.match(
    nodeTestArguments({ [CONCURRENCY_VARIABLE]: "x" }, ["a"]).problem,
    /STOCK_COPILOT_NODE_TEST_CONCURRENCY=x/u,
  );
});

const childEnv = (extra) => ({
  ...Object.fromEntries(
    Object.entries(process.env).filter(
      ([key]) => key !== "NODE_TEST_CONTEXT" && key !== CONCURRENCY_VARIABLE,
    ),
  ),
  ...extra,
});

test("node-test and slow-tests stop before running tests on a bad concurrency value", () => {
  for (const args of [
    ["harness/ci/node-test.mjs", "missing/*.test.mjs"],
    ["harness/ci/slow-tests.mjs", "--only-slow", "node", "missing/*.test.mjs"],
  ]) {
    const result = spawnSync(process.execPath, args, {
      cwd: root,
      encoding: "utf8",
      env: childEnv({ [CONCURRENCY_VARIABLE]: "zero" }),
    });
    assert.equal(result.status, 2, args.join(" "));
    assert.match(result.stderr, /STOCK_COPILOT_NODE_TEST_CONCURRENCY=zero/u);
  }
});

test("node-test runs the given test files with the chosen concurrency", () => {
  const folder = mkdtempSync(join(tmpdir(), "node-test-"));
  writeFileSync(
    join(folder, "pass.test.mjs"),
    'import { test } from "node:test";\ntest("passes", () => {});\n',
  );
  writeFileSync(
    join(folder, "fail.test.mjs"),
    'import { test } from "node:test";\ntest("fails", () => { throw new Error("x"); });\n',
  );
  const run = (file, extra) =>
    spawnSync(
      process.execPath,
      [join(root, "harness/ci/node-test.mjs"), "--test-reporter=tap", file],
      { cwd: folder, encoding: "utf8", env: childEnv(extra) },
    );
  for (const extra of [{ [CONCURRENCY_VARIABLE]: "1" }, { CI: "true" }, {}]) {
    const passed = run("pass.test.mjs", extra);
    assert.equal(passed.status, 0, passed.stdout + passed.stderr);
    assert.match(passed.stdout, /^ok \d+ - passes$/mu);
    assert.notEqual(run("fail.test.mjs", extra).status, 0);
  }
});
