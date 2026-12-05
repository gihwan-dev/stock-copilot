import { strict as assert } from "node:assert";
import { rmSync } from "node:fs";
import { after, test } from "node:test";
import { codexPreTool } from "../adapter.mjs";
import {
  createFixture,
  projectFor,
} from "../../claude-hooks/tests/fixture.mjs";

const f = createFixture();

after(() => rmSync(f.base, { recursive: true, force: true }));

const shell = (command, lock) =>
  codexPreTool(
    { tool_name: "Bash", cwd: f.worktree, tool_input: { command } },
    projectFor(f, { lock }),
    f.worktree,
  );

test("a Codex worktree session regenerates protected harness files with only a warning while the lock is off", () => {
  for (const command of [
    "node harness/claude-hooks/hashes.mjs --write",
    "node harness/codex-hooks/config.mjs --write",
  ]) {
    const output = shell(command, "off");
    assert.equal(
      output.hookSpecificOutput.permissionDecision,
      undefined,
      command,
    );
    assert.match(output.systemMessage, /harness-write-mode/u, command);
    assert.equal(
      shell(command, "on").hookSpecificOutput.permissionDecision,
      "deny",
      command,
    );
  }
});

test("a Codex worktree session may edit protected paths with only a warning while the lock is off", () => {
  const output = codexPreTool(
    {
      tool_name: "apply_patch",
      cwd: f.worktree,
      tool_input: {
        command:
          "*** Begin Patch\n*** Update File: justfile\n@@\n-fixture\n+changed\n*** End Patch",
      },
    },
    projectFor(f),
    f.worktree,
  );
  assert.equal(output.hookSpecificOutput.permissionDecision, undefined);
  assert.match(output.systemMessage, /protected-path/u);
});

test("a Codex worktree session still cannot skip hooks, force push or change git config", () => {
  for (const command of [
    "git commit --no-verify -m x",
    "git push --force origin side",
    "git config commit.gpgsign true",
  ]) {
    assert.equal(
      shell(command, "off").hookSpecificOutput.permissionDecision,
      "deny",
      command,
    );
  }
});
