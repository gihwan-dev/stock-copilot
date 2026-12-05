import { strict as assert } from "node:assert";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { after, test } from "node:test";
import { actorInput, antigravityPreTool } from "../adapter.mjs";
import { toolSession } from "../dispatch.mjs";
import { gitEnvironment, LOCK } from "../../../.claude/hooks/lib/project.mjs";
import { ROLE } from "../../../.claude/hooks/lib/roles.mjs";
import {
  createFixture,
  projectFor,
  repoRoot,
} from "../../claude-hooks/tests/fixture.mjs";

const f = createFixture();
for (const path of [
  "harness/claude-hooks",
  "harness/agent-writable.txt",
  "harness/sandbox/policy.json",
  "harness/arch-check/rules.toml",
]) {
  mkdirSync(join(f.root, path, ".."), { recursive: true });
  cpSync(join(repoRoot, path), join(f.root, path), { recursive: true });
}
const second = join(f.base, "second");
execFileSync(
  "git",
  ["worktree", "add", "--quiet", "-b", "orca/second", second],
  {
    cwd: f.root,
    env: gitEnvironment(),
    stdio: "pipe",
  },
);
const fakeHome = join(f.base, "orca-home");

after(() => rmSync(f.base, { recursive: true, force: true }));

const runCli = (input, cwd) => {
  const env = {
    ...process.env,
    STOCK_COPILOT_HARNESS_STATE: join(f.base, "state"),
  };
  delete env.T3CODE_THREAD_ID;
  return spawnSync(
    process.execPath,
    [join(repoRoot, "harness/antigravity-hooks/dispatch.mjs"), "PreToolUse"],
    { cwd, input: JSON.stringify(input), encoding: "utf8", env },
  );
};

const decisionOf = (result) => JSON.parse(result.stdout.trim()).decision;

test("the tool working directory picks the session worktree when Antigravity runs the hook from another registered worktree", () => {
  assert.equal(toolSession({ cwd: second }, f.worktree).root, second);
  assert.equal(
    toolSession({ cwd: join(second, "docs") }, f.worktree).root,
    second,
  );
  assert.equal(toolSession({}, f.worktree).root, f.worktree);
  assert.equal(toolSession({ cwd: "docs" }, f.worktree).root, f.worktree);
  assert.equal(toolSession({ cwd: f.outside }, f.worktree).root, f.worktree);
  assert.equal(
    toolSession({ cwd: join(f.base, "missing") }, f.worktree).root,
    f.worktree,
  );
});

test("a read in a sibling Orca worktree is no longer refused as outside the session worktree", () => {
  const result = runCli(
    {
      hookEventName: "PreToolUse",
      cwd: second,
      modelName: "gemini-4-neon-high",
      toolCall: {
        id: "orca-read",
        name: "read_file",
        args: { Path: join(second, "docs/notes.md") },
      },
    },
    f.worktree,
  );
  assert.equal(result.status, 0, result.stderr);
  assert.equal(decisionOf(result), "allow", result.stdout);
});

test("the session still refuses writes into a worktree other than the tool working directory", () => {
  const result = runCli(
    {
      hookEventName: "PreToolUse",
      cwd: second,
      modelName: "gemini-4-neon-high",
      toolCall: {
        id: "orca-cross-write",
        name: "write_file",
        args: { Path: join(f.worktree, "docs/notes.md"), Content: "x" },
      },
    },
    f.worktree,
  );
  assert.equal(result.status, 0, result.stderr);
  assert.equal(decisionOf(result), "deny", result.stdout);
});

test("a tool working directory outside the repository stays refused", () => {
  const result = runCli(
    {
      hookEventName: "PreToolUse",
      cwd: f.outside,
      modelName: "gemini-4-neon-high",
      toolCall: {
        id: "orca-outside",
        name: "run_command",
        args: { CommandLine: "ls" },
      },
    },
    f.worktree,
  );
  assert.equal(result.status, 0, result.stderr);
  assert.equal(decisionOf(result), "deny", result.stdout);
  assert.match(result.stdout, /세션 작업 사본 밖/u);
});

test("gemini-4-neon high and xhigh work as implementers while lower levels stay reviewers", () => {
  const project = projectFor(f);
  const roleFor = (modelName) =>
    actorInput({ modelName }, project, second, {
      branch: "orca/second",
      threadId: undefined,
    }).role;
  assert.equal(roleFor("gemini-4-neon-high"), ROLE.implementer);
  assert.equal(roleFor("gemini-4-neon-xhigh"), ROLE.implementer);
  assert.equal(roleFor(" Gemini-4-Neon-High "), ROLE.implementer);
  assert.equal(roleFor("gemini-4-neon-medium"), ROLE.reviewer);
  assert.equal(roleFor("gemini-4-neon-low"), ROLE.reviewer);
  assert.equal(roleFor("gemini-4-neon-highest"), ROLE.reviewer);
  assert.equal(roleFor(undefined), ROLE.reviewer);
});

const runIn = (command, modelName, lock) =>
  antigravityPreTool(
    {
      hookEventName: "PreToolUse",
      cwd: second,
      modelName,
      toolCall: {
        id: "orca-generator",
        name: "run_command",
        args: { CommandLine: command },
      },
    },
    { ...projectFor(f, { lock }), ownedWorktree: second },
    second,
    { home: fakeHome, branch: "orca/second", threadId: undefined },
  ).decision;

test("an Antigravity implementer regenerates protected harness files while reviewers and the lock still refuse", () => {
  const generators = [
    "node harness/claude-hooks/hashes.mjs --write",
    "node harness/codex-hooks/config.mjs --write",
    "node harness/antigravity-hooks/config.mjs --write",
    "node harness/sandbox/fragment.mjs --write",
    'node "$GENERATOR" --write',
  ];
  for (const command of generators) {
    assert.equal(
      runIn(command, "gemini-4-neon-high", LOCK.off),
      "allow",
      command,
    );
    assert.equal(
      runIn(command, "gemini-4-neon-medium", LOCK.off),
      "deny",
      command,
    );
    assert.equal(
      runIn(command, "gemini-4-neon-high", LOCK.on),
      "deny",
      command,
    );
  }
});

test("dangerous commands stay refused for an Antigravity implementer", () => {
  for (const command of [
    "git commit --no-verify -m x",
    "git push --force origin orca/second",
    "git config user.signingkey x",
    "LEFTHOOK=0 git commit -m x",
    "cat ~/.ssh/id_ed25519",
  ]) {
    assert.equal(
      runIn(command, "gemini-4-neon-high", LOCK.off),
      "deny",
      command,
    );
  }
});
