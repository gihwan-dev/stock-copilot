import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../test-temp.mjs";
import {
  dumpJustfile,
  globMatches,
  runnerGlobs,
} from "../../check-list/list.mjs";
import {
  MANIFEST_FILE,
  ONLY_SLOW,
  RUNNER_FILE,
  changedFiles,
  manifestProblems,
  modeFor,
  nextestArguments,
  nodeArguments,
  readManifest,
  triggered,
} from "../slow-tests.mjs";

const root = resolve(".");
const manifest = readManifest(root);

const sample = {
  groups: { lint: ["apps/desktop/eslint/"] },
  node: [
    {
      file: "apps/desktop/tests/a.test.mjs",
      name: "slow (a) / b",
      triggers: ["@lint", "harness/a/"],
      reason: "r",
    },
    {
      file: "harness/ci/tests/c.test.mjs",
      name: "slow c",
      triggers: ["harness/c/"],
      reason: "r",
    },
  ],
  nextest: [
    {
      binary: "xtask::bin/xtask",
      name: "m::slow_one",
      triggers: ["harness/one/"],
      reason: "r",
    },
    {
      binary: "xtask::bin/xtask",
      name: "m::slow_two",
      triggers: ["harness/two/"],
      reason: "r",
    },
  ],
};

const gate = (changed) => ({ kind: "gate", changed });

test("the real manifest names existing tests with filled reasons and known trigger groups", () => {
  assert.deepEqual(manifestProblems(manifest, root), []);
  assert.ok(manifest.node.length > 0);
  assert.ok(manifest.nextest.length > 0);
});

test("every slow node test lives in a file a just check runner reaches", () => {
  const globs = runnerGlobs(dumpJustfile(join(root, "justfile")));
  assert.deepEqual(
    manifest.node
      .filter((entry) => !globs.some((glob) => globMatches(glob, entry.file)))
      .map((entry) => entry.file),
    [],
  );
});

test("manifest problems name missing tests, unknown groups, empty triggers and duplicates", () => {
  const broken = {
    groups: { lint: [] },
    node: [
      { ...sample.node[0], name: "absent test", triggers: ["@nothing"] },
      { ...sample.node[0], file: "apps/desktop/tests/none.test.mjs" },
    ],
    nextest: [
      { ...sample.nextest[0], triggers: [] },
      { ...sample.nextest[0], triggers: [] },
    ],
  };
  const problems = manifestProblems(broken, root);
  assert.ok(problems.some((problem) => problem.includes("묶음 lint")));
  assert.ok(problems.some((problem) => problem.includes("없는 묶음 @nothing")));
  assert.ok(problems.some((problem) => problem.includes('"absent test"')));
  assert.ok(problems.some((problem) => problem.includes("none.test.mjs")));
  assert.ok(problems.some((problem) => problem.includes("triggers는")));
  assert.ok(problems.some((problem) => problem.includes("두 번 있다")));
  assert.ok(problems.some((problem) => problem.includes("m::slow_one가 없다")));
  assert.deepEqual(manifestProblems({ node: [], nextest: [] }, root), [
    `${MANIFEST_FILE}: groups, node, nextest 세 칸만 있어야 한다`,
  ]);
});

test("a slow test runs in the gate only when its file, a trigger, a group path or the selection itself changed", () => {
  const [entry] = sample.node;
  assert.equal(triggered(sample, entry, []), false);
  assert.equal(triggered(sample, entry, ["crates/domain/src/lib.rs"]), false);
  assert.equal(triggered(sample, entry, ["harness/ab/x"]), false);
  for (const path of [
    "apps/desktop/tests/a.test.mjs",
    "harness/a/data.json",
    "apps/desktop/eslint/rule.mjs",
    MANIFEST_FILE,
    RUNNER_FILE,
  ])
    assert.equal(triggered(sample, entry, [path]), true, path);
});

test("gate node arguments run the whole glob and defer exactly the untriggered slow tests of that glob", () => {
  const planned = nodeArguments(
    sample,
    gate(["harness/c/x"]),
    "apps/desktop/tests/*.test.mjs",
  );
  assert.deepEqual(
    planned.deferred.map((entry) => entry.name),
    ["slow (a) / b"],
  );
  assert.deepEqual(planned.run, []);
  assert.deepEqual(planned.args, [
    "--test",
    "--test-skip-pattern=/^slow \\(a\\) \\/ b$/",
    "apps/desktop/tests/*.test.mjs",
  ]);
  assert.deepEqual(
    nodeArguments(
      sample,
      gate(["harness/a/x"]),
      "apps/desktop/tests/*.test.mjs",
    ).args,
    ["--test", "apps/desktop/tests/*.test.mjs"],
  );
  assert.deepEqual(
    nodeArguments(
      sample,
      { kind: "everything", reason: "r" },
      "apps/desktop/tests/*.test.mjs",
    ).args,
    ["--test", "apps/desktop/tests/*.test.mjs"],
  );
});

test("only-slow node arguments run exactly the slow tests of the glob and nothing when none live there", () => {
  assert.deepEqual(
    nodeArguments(
      sample,
      { kind: "only-slow" },
      "apps/desktop/tests/*.test.mjs",
    ).args,
    [
      "--test",
      "--test-name-pattern=/^slow \\(a\\) \\/ b$/",
      "apps/desktop/tests/a.test.mjs",
    ],
  );
  assert.equal(
    nodeArguments(
      sample,
      { kind: "only-slow" },
      "harness/claude-hooks/tests/*.test.mjs",
    ).args,
    undefined,
  );
});

test("nextest arguments exclude untriggered slow tests in the gate and select only them for the schedule", () => {
  const base = ["nextest", "run", "--workspace", "--locked"];
  assert.deepEqual(nextestArguments(sample, gate(["harness/one/x"])).args, [
    ...base,
    "-E",
    "not ((binary_id(xtask::bin/xtask) & test(=m::slow_two)))",
  ]);
  assert.deepEqual(
    nextestArguments(sample, gate(["harness/one/x", "harness/two/y"])).args,
    base,
  );
  assert.deepEqual(
    nextestArguments(sample, { kind: "everything", reason: "r" }).args,
    base,
  );
  assert.deepEqual(nextestArguments(sample, { kind: "only-slow" }).args, [
    ...base,
    "-E",
    "(binary_id(xtask::bin/xtask) & test(=m::slow_one)) | (binary_id(xtask::bin/xtask) & test(=m::slow_two))",
  ]);
});

test("an empty base or an unreadable base runs every slow test and a commit base reads the diff", () => {
  assert.equal(modeFor(root, "").kind, "everything");
  assert.equal(modeFor(root, ONLY_SLOW).kind, "only-slow");
  assert.equal(modeFor(root, "no-such-commit-xyz").kind, "everything");
  const folder = mkdtempSync(join(tmpdir(), "slow-tests-git-"));
  const git = (...args) =>
    spawnSync(
      "git",
      [
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.invalid",
        "-c",
        "commit.gpgsign=false",
        ...args,
      ],
      { cwd: folder, encoding: "utf8" },
    );
  assert.equal(git("init", "-q").status, 0);
  writeFileSync(join(folder, "kept.txt"), "a");
  assert.equal(git("add", ".").status, 0);
  assert.equal(git("commit", "-q", "-m", "a").status, 0);
  mkdirSync(join(folder, "harness/a"), { recursive: true });
  writeFileSync(join(folder, "kept.txt"), "b");
  writeFileSync(join(folder, "harness/a/new.json"), "{}");
  assert.deepEqual(changedFiles(folder, "HEAD").lines, [
    "harness/a/new.json",
    "kept.txt",
  ]);
  assert.deepEqual(modeFor(folder, "HEAD"), {
    kind: "gate",
    changed: ["harness/a/new.json", "kept.txt"],
  });
});

test("node skip and name patterns built by the runner skip or select exactly the named test", () => {
  const folder = mkdtempSync(join(tmpdir(), "slow-tests-node-"));
  const file = join(folder, "probe.test.mjs");
  writeFileSync(
    file,
    [
      'import { test } from "node:test";',
      'test("slow (a) / b", () => {});',
      'test("slow (a) / b and more", () => {});',
      'test("fast", () => {});',
    ].join("\n"),
  );
  const ran = (pattern) => {
    const result = spawnSync(
      process.execPath,
      ["--test", "--test-reporter=tap", pattern, file],
      {
        encoding: "utf8",
        env: Object.fromEntries(
          Object.entries(process.env).filter(
            ([key]) => key !== "NODE_TEST_CONTEXT",
          ),
        ),
      },
    );
    assert.equal(result.status, 0, result.stdout + result.stderr);
    return result.stdout
      .split("\n")
      .filter((line) => /^ok \d+ - /u.test(line) && !line.includes("# SKIP"))
      .map((line) => line.replace(/^ok \d+ - /u, ""));
  };
  const names = { ...sample.node[0], file: "probe.test.mjs" };
  const local = { ...sample, node: [names] };
  const [, skipFlag] = nodeArguments(local, gate([]), "*.test.mjs").args;
  assert.deepEqual(ran(skipFlag), ["slow (a) / b and more", "fast"]);
  const [, nameFlag] = nodeArguments(
    local,
    { kind: "only-slow" },
    "*.test.mjs",
  ).args;
  assert.deepEqual(ran(nameFlag), ["slow (a) / b"]);
});
