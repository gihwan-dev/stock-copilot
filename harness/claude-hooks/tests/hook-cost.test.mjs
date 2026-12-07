import { strict as assert } from "node:assert";
import { execFileSync, spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../../ci/test-temp.mjs";
import { decideBash } from "../../../.claude/hooks/lib/bash-guard.mjs";
import { decideEdit } from "../../../.claude/hooks/lib/edit-guard.mjs";
import { locate } from "../../../.claude/hooks/lib/paths.mjs";
import {
  LOCK,
  gitEnvironment,
  hasWorktree,
  lazyProject,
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
import {
  createFixture,
  placeholders,
  readJson,
  realAllowlist,
  realRules,
  repoRoot,
  roleInput,
  ruleSet,
} from "./fixture.mjs";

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
  const spaced = ["\v", "\f", "\v\n", " \n", "\t\n", "\r\n"].map(
    (tail, index) => {
      const path = join(fixture.base, `spaced-${index}`);
      git(
        fixture.root,
        "worktree",
        "add",
        "--quiet",
        "-b",
        `spaced-${index}`,
        path,
      );
      writeFileSync(
        join(administrativeOf(path), "gitdir"),
        `${path}/.git${tail}`,
      );
      return path;
    },
  );
  const deleted = join(fixture.base, "deleted");
  git(fixture.root, "worktree", "add", "--quiet", "-b", "deleted", deleted);
  rmSync(deleted, { recursive: true, force: true });
  const forged = join(fixture.base, "forged");
  mkdirSync(forged);
  writeFileSync(
    join(forged, ".git"),
    `gitdir: ${administrativeOf(extra[0])}\n`,
  );
  return { ...fixture, extra, nested, slashed, spaced, deleted, forged };
};

const administrativeOf = (path) =>
  git(path, "rev-parse", "--absolute-git-dir").toString().trim();

const caseVariant = (path) =>
  `${dirname(path)}/${basename(path).toUpperCase()}`;

const probesOf = (roots) => [
  ...roots.flatMap((root) => [
    root,
    `${root}/x`,
    `${root}/docs/notes.md`,
    `${root}/.git`,
    `${root}/a/b/c.txt`,
    dirname(root),
    `${dirname(root)}/sibling/x`,
    caseVariant(root),
    `${caseVariant(root)}/x`,
  ]),
  "/",
  "/x",
];

const assertSameRoots = (root, extraRoots) => {
  const all = worktreesOf(root);
  const index = worktreeIndex(root);
  for (const probe of probesOf([...all, ...extraRoots])) {
    assert.deepEqual(locate(probe, index), locate(probe, all), probe);
    assert.equal(index.has(probe), all.includes(probe), probe);
    assert.equal(
      owningWorktree({ worktreeIndex: index }, probe),
      owningWorktree({ worktrees: all }, probe),
      probe,
    );
  }
  assert.deepEqual(index.all(), all);
  return all;
};

test("the worktree index gives the same roots as the full worktree list", () => {
  const fixture = crowdedFixture();
  const outsiders = [
    fixture.slashed,
    ...fixture.spaced.slice(0, 3),
    fixture.deleted,
    fixture.forged,
    join(fixture.base, "wx"),
    caseVariant(fixture.worktree),
    fixture.outside,
  ];
  const all = assertSameRoots(fixture.root, outsiders);
  assert.deepEqual(
    [fixture.nested, ...fixture.extra, ...fixture.spaced.slice(3)].filter(
      (path) => !all.includes(path),
    ),
    [],
  );
  assert.deepEqual(
    outsiders.filter((path) => all.includes(path)),
    [],
  );
});

const seededRepository = () => {
  const base = realpathSync(mkdtempSync(join(tmpdir(), "claude-hooks-cost-")));
  const seed = join(base, "seed");
  mkdirSync(seed);
  writeFileSync(join(seed, "a.txt"), "a\n");
  git(seed, "init", "--quiet", "-b", "master");
  git(seed, "add", "--all");
  git(
    seed,
    "-c",
    "user.name=hooks",
    "-c",
    "user.email=hooks@example.invalid",
    "-c",
    "commit.gpgsign=false",
    "commit",
    "--quiet",
    "-m",
    "seed",
  );
  return { base, seed };
};

test("bare and separate git folder layouts give the same roots", () => {
  const { base, seed } = seededRepository();
  const bare = join(base, "bare");
  mkdirSync(bare);
  git(base, "clone", "--quiet", "--bare", seed, join(bare, ".git"));
  const fromBare = join(base, "from-bare");
  git(join(bare, ".git"), "worktree", "add", "--quiet", "-b", "b", fromBare);
  assert.ok(assertSameRoots(fromBare, [bare]).includes(bare));
  const store = join(base, "store");
  mkdirSync(store);
  const separate = join(base, "separate");
  git(
    base,
    "clone",
    "--quiet",
    "--separate-git-dir",
    join(store, "repo.git"),
    seed,
    separate,
  );
  const fromSeparate = join(base, "from-separate");
  git(separate, "worktree", "add", "--quiet", "-b", "s", fromSeparate);
  assert.ok(!assertSameRoots(fromSeparate, [separate]).includes(separate));
  assert.ok(assertSameRoots(separate, [fromSeparate]).includes(separate));
});

const bashCases = readJson("harness/claude-hooks/bash-cases.json");
const editCases = readJson("harness/claude-hooks/edit-cases.json");

test("every bash and edit case keeps its decision on the lazily built project", () => {
  const fixture = createFixture();
  const fill = placeholders(fixture);
  const projectWith = (lock) =>
    lazyProject({
      root: fixture.root,
      lock: lock === "on" ? LOCK.on : LOCK.off,
      allowlist: realAllowlist,
      rules: realRules,
    });
  const bashWrong = bashCases.filter((item) => {
    const verdict = decideBash(
      {
        hook_event_name: "PreToolUse",
        tool_name: "Bash",
        tool_input: {
          command: fill(item.command),
          ...(item.sandbox === true ? { dangerouslyDisableSandbox: true } : {}),
        },
        cwd: fill(item.cwd ?? "{root}"),
        ...roleInput(item.role),
      },
      projectWith(item.lock),
    );
    return (
      verdict.decision !== item.decision ||
      JSON.stringify(ruleSet(verdict)) !== JSON.stringify(item.rules)
    );
  });
  const editWrong = editCases.filter((item) => {
    const tool = item.tool ?? "Write";
    const path = item.path === null ? undefined : fill(item.path);
    const key = tool === "NotebookEdit" ? "notebook_path" : "file_path";
    const verdict = decideEdit(
      {
        hook_event_name: "PreToolUse",
        tool_name: tool,
        tool_input: path === undefined ? {} : { [key]: path, content: "x\n" },
        cwd: fixture.root,
        ...roleInput(item.role),
      },
      projectWith(item.lock),
    );
    return (
      verdict.decision !== item.decision ||
      JSON.stringify(ruleSet(verdict)) !== JSON.stringify(item.rules)
    );
  });
  assert.ok(bashCases.length > 0 && editCases.length > 0);
  assert.deepEqual(
    [
      ...bashWrong.map((item) => item.command),
      ...editWrong.map((item) => item.path),
    ],
    [],
  );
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
