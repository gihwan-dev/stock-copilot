import { strict as assert } from "node:assert";
import { execFileSync, spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../../ci/test-temp.mjs";
import { locate } from "../../../.claude/hooks/lib/paths.mjs";
import {
  gitEnvironment,
  hasWorktree,
  loadProject,
  owningWorktree,
  withProject,
  worktreeIndex,
  worktreesFor,
  worktreesOf,
} from "../../../.claude/hooks/lib/project.mjs";
import {
  SLOW_HOOK_MS,
  TIMING_FILE,
  TIMING_VARIABLE,
  shouldRecord,
} from "../../../.claude/hooks/lib/timing.mjs";
import { createFixture, repoRoot } from "./fixture.mjs";

const git = (cwd, ...args) =>
  execFileSync("git", args, { cwd, env: gitEnvironment(), stdio: "pipe" });

const crowdedFixture = () => {
  const fixture = createFixture();
  const extra = Array.from({ length: 6 }, (_, index) =>
    join(fixture.base, `extra-${index}`),
  );
  extra.forEach((path, index) =>
    git(
      fixture.root,
      "worktree",
      "add",
      "--quiet",
      "-b",
      `extra-${index}`,
      path,
    ),
  );
  const nested = join(fixture.root, "nested", "inner");
  mkdirSync(dirname(nested), { recursive: true });
  git(fixture.root, "worktree", "add", "--quiet", "-b", "nested", nested);
  const slashed = join(fixture.base, "slashed");
  git(fixture.root, "worktree", "add", "--quiet", "-b", "slashed", slashed);
  const administrative = git(slashed, "rev-parse", "--absolute-git-dir")
    .toString()
    .trim();
  writeFileSync(join(administrative, "gitdir"), `${slashed}/.git/\n`);
  return { ...fixture, extra, nested, slashed };
};

const probesOf = (fixture, roots) => [
  ...roots.flatMap((root) => [
    root,
    `${root}/x`,
    `${root}/docs/notes.md`,
    `${root}/.git`,
    `${root}/a/b/c.txt`,
    dirname(root),
    `${dirname(root)}/sibling/x`,
  ]),
  join(fixture.base, "wx"),
  join(fixture.base, "wx", "x"),
  join(fixture.slashed, "x"),
  join(fixture.outside, "x"),
  "/",
  "/x",
];

test("the worktree index gives the same roots as the full worktree list", () => {
  const fixture = crowdedFixture();
  const all = worktreesOf(fixture.root);
  assert.ok(all.includes(fixture.nested));
  assert.ok(!all.includes(fixture.slashed));
  assert.ok(!all.includes(join(fixture.base, "wx")));
  const index = worktreeIndex(fixture.root);
  for (const probe of probesOf(fixture, [...all, fixture.slashed])) {
    assert.deepEqual(locate(probe, index), locate(probe, all), probe);
    assert.equal(index.has(probe), all.includes(probe), probe);
    assert.equal(
      owningWorktree({ worktreeIndex: index }, probe),
      owningWorktree({ worktrees: all }, probe),
      probe,
    );
  }
  assert.deepEqual(index.all(), all);
});

test("a loaded project keeps the full lists but builds them only when read", () => {
  const fixture = crowdedFixture();
  const project = loadProject(repoRoot);
  const scoped = withProject(project, { ownedWorktree: fixture.root });
  assert.equal(scoped.ownedWorktree, fixture.root);
  assert.equal(worktreesFor(scoped), project.worktreeIndex);
  assert.deepEqual(scoped.worktrees, worktreesOf(repoRoot));
  assert.ok(hasWorktree(scoped, repoRoot));
  assert.ok(!hasWorktree(scoped, fixture.root));
  assert.ok(hasWorktree({ worktrees: [fixture.root] }, fixture.root));
});

const COUNTER = `import childProcess from "node:child_process";
import { appendFileSync } from "node:fs";
import { syncBuiltinESMExports } from "node:module";
for (const name of ["execFileSync", "spawnSync", "execSync", "spawn", "execFile", "exec"]) {
  const original = childProcess[name];
  childProcess[name] = function counted(file, args, ...rest) {
    appendFileSync(process.env.HOOK_SPAWN_LOG, JSON.stringify([file, ...(Array.isArray(args) ? args : [])]) + "\\n");
    return original.call(this, file, args, ...rest);
  };
}
syncBuiltinESMExports();
`;

const runCounted = (hook, input) => {
  const base = realpathSync(mkdtempSync(join(tmpdir(), "claude-hooks-cost-")));
  const counter = join(base, "counter.mjs");
  const log = join(base, "spawns.jsonl");
  const state = join(base, "state");
  writeFileSync(counter, COUNTER);
  const run = spawnSync(
    process.execPath,
    ["--import", counter, join(repoRoot, ".claude/hooks", hook)],
    {
      input: JSON.stringify(input),
      encoding: "utf8",
      env: {
        ...process.env,
        HOOK_SPAWN_LOG: log,
        STOCK_COPILOT_HARNESS_STATE: state,
        [TIMING_VARIABLE]: "all",
      },
    },
  );
  assert.equal(run.status, 0, run.stderr);
  const spawns = existsSync(log)
    ? readFileSync(log, "utf8")
        .trim()
        .split("\n")
        .map((line) => JSON.parse(line))
    : [];
  const timing = readFileSync(join(state, TIMING_FILE), "utf8")
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
  return { run, spawns, timing };
};

test("guard-bash starts no process for a command that writes nothing", () => {
  const { spawns, timing } = runCounted("guard-bash.mjs", {
    tool_name: "Bash",
    tool_input: { command: "echo ok" },
    cwd: repoRoot,
  });
  assert.deepEqual(spawns, []);
  assert.equal(timing.length, 1);
  assert.equal(timing[0].hook, "guard-bash");
  assert.deepEqual(
    timing[0].steps.map((step) => step.label),
    ["input", "project", "decide"],
  );
});

test("guard-edit reads one git fact and never lists every worktree", () => {
  const { spawns, timing } = runCounted("guard-edit.mjs", {
    tool_name: "Edit",
    tool_input: {
      file_path: join(repoRoot, "docs", "hook-cost-probe.md"),
      old_string: "a",
      new_string: "b",
    },
    cwd: repoRoot,
  });
  assert.ok(spawns.length <= 1, JSON.stringify(spawns));
  assert.ok(
    spawns.every((argv) => !argv.includes("worktree")),
    JSON.stringify(spawns),
  );
  assert.equal(timing[0].hook, "guard-edit");
});

test("slow hooks are recorded, fast ones only on request", () => {
  assert.equal(shouldRecord(SLOW_HOOK_MS - 1, {}), false);
  assert.equal(shouldRecord(SLOW_HOOK_MS, {}), true);
  assert.equal(shouldRecord(1, { [TIMING_VARIABLE]: "all" }), true);
  assert.equal(
    shouldRecord(SLOW_HOOK_MS * 10, { [TIMING_VARIABLE]: "off" }),
    false,
  );
});
