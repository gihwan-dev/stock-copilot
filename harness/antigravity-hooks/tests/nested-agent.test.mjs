import { strict as assert } from "node:assert";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { after, test } from "node:test";
import { gitEnvironment } from "../../../.claude/hooks/lib/project.mjs";
import { createFixture, repoRoot } from "../../claude-hooks/tests/fixture.mjs";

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
const linked = join(f.base, "linked-worker");
execFileSync(
  "git",
  ["worktree", "add", "--quiet", "-b", "orca/linked", linked],
  { cwd: f.root, env: gitEnvironment(), stdio: "pipe" },
);
const hookDir = join(linked, ".agents");
mkdirSync(hookDir, { recursive: true });
const botHome = join(f.outside, "bot-home");
mkdirSync(botHome, { recursive: true });

after(() => rmSync(f.base, { recursive: true, force: true }));

const runCommand = (input, command) => {
  const env = {
    ...process.env,
    STOCK_COPILOT_HARNESS_STATE: join(f.base, "state"),
  };
  delete env.T3CODE_THREAD_ID;
  const result = spawnSync(
    process.execPath,
    [join(repoRoot, "harness/antigravity-hooks/dispatch.mjs"), "PreToolUse"],
    {
      cwd: hookDir,
      input: JSON.stringify({
        hookEventName: "PreToolUse",
        ...input,
        toolCall: {
          id: "nested-agent",
          name: "run_command",
          args: { CommandLine: command },
        },
      }),
      encoding: "utf8",
      env,
    },
  );
  assert.equal(result.status, 0, result.stderr);
  return JSON.parse(result.stdout.trim());
};

const NESTED_AGENTS = [
  "agy chat hi",
  "gemini -p hi",
  "/Users/x/.local/bin/agy chat hi",
  "env FOO=1 gemini -p hi",
  "npx @google/gemini-cli@latest -p hi",
  "bunx gemini",
  "yarn dlx @google/gemini-cli",
  "sh -c 'agy chat hi'",
  "time -p agy",
  "bun --bun x gemini",
  "orca terminal create --command agy",
  "orca terminal split --terminal t --command 'gemini -p hi'",
  "claude -p hi",
  "codex exec hi",
];

const ORCA_AGENT_LAUNCHES = [
  "orca orchestration worker-start --spec x --worktree current --agent gemini --json",
  "orca orchestration worker-start --spec x --worktree current --agent antigravity --json",
  "orca orchestration worker-start --spec x --agent=opencode",
  "orca agent launch --agent antigravity --json",
  "orca automations create --name x --provider antigravity --prompt hi --once",
  "orca automations run a1",
];

const RUNNER_ARGUMENTS = [
  "tmux new -d gemini",
  "screen -dm agy",
  "watch gemini",
  "ssh host gemini",
];

test("a worker session inside a worktree cannot start a nested agent CLI", () => {
  for (const modelName of ["gemini-4-neon-xhigh", "gemini-4-neon-high"]) {
    for (const command of NESTED_AGENTS) {
      const verdict = runCommand(
        { cwd: linked, workspacePaths: [linked, botHome], modelName },
        command,
      );
      assert.equal(verdict.decision, "deny", `${modelName}: ${command}`);
      assert.match(verdict.reason, /denied-commands/u, command);
    }
    for (const [commands, rule] of [
      [ORCA_AGENT_LAUNCHES, /orca-launch/u],
      [RUNNER_ARGUMENTS, /agent-argument/u],
    ]) {
      for (const command of commands) {
        const verdict = runCommand(
          { cwd: linked, workspacePaths: [linked, botHome], modelName },
          command,
        );
        assert.equal(verdict.decision, "deny", `${modelName}: ${command}`);
        assert.match(verdict.reason, rule, command);
      }
    }
  }
});

test("the bot session outside the repository still starts workers through orca", () => {
  for (const command of [
    '"${ORCA_CLI_COMMAND:-orca}" orchestration worker-start --spec x --worktree current --agent antigravity --json',
    "orca orchestration worker-start --spec x --worktree current --agent claude --json",
    "orca orchestration worker-start --spec x --worktree current --agent gemini --json",
    "orca agent launch --agent antigravity --json",
    "orca automations create --name x --provider antigravity --prompt hi --once",
    "orca terminal create --command agy",
    "orca terminal split --terminal t --command 'gemini -p hi'",
  ]) {
    assert.equal(
      runCommand(
        {
          cwd: botHome,
          workspacePaths: [botHome, linked],
          modelName: "gemini-4-carbon-high",
        },
        command,
      ).decision,
      "allow",
      command,
    );
  }
});
