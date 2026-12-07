import { strict as assert } from "node:assert";
import { execFileSync, spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { mkdtempSync } from "../../ci/test-temp.mjs";
import { gitEnvironment } from "../../../.claude/hooks/lib/project.mjs";
import {
  STEP_KIND,
  TIMING_FILE,
  TIMING_VARIABLE,
} from "../../../.claude/hooks/lib/timing.mjs";
import { IMPLEMENTER_MARKER } from "../adapter.mjs";
import { dispatchEvent, sessionFacts, switchedFacts } from "../dispatch.mjs";
import { sessionProject } from "../../codex-hooks/session.mjs";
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
after(() => rmSync(f.base, { recursive: true, force: true }));

const git = (cwd, ...args) =>
  execFileSync("git", ["-C", cwd, ...args], {
    env: gitEnvironment(),
    encoding: "utf8",
    stdio: ["ignore", "pipe", "ignore"],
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

const dispatchScript = join(repoRoot, "harness/antigravity-hooks/dispatch.mjs");

const countedDispatch = (event, input, cwd = f.worktree) => {
  const base = realpathSync(mkdtempSync(join(tmpdir(), "agy-spawns-")));
  try {
    const counter = join(base, "counter.mjs");
    const log = join(base, "spawns.jsonl");
    writeFileSync(counter, COUNTER);
    const env = {
      ...process.env,
      HOOK_SPAWN_LOG: log,
      STOCK_COPILOT_HARNESS_STATE: join(base, "state"),
      [TIMING_VARIABLE]: "all",
    };
    delete env.T3CODE_THREAD_ID;
    const result = spawnSync(
      process.execPath,
      ["--import", counter, dispatchScript, event],
      { cwd, input: JSON.stringify(input), encoding: "utf8", env },
    );
    assert.equal(result.status, 0, result.stderr);
    const spawns = existsSync(log)
      ? readFileSync(log, "utf8")
          .trim()
          .split("\n")
          .map((line) => JSON.parse(line))
      : [];
    const timingFile = join(base, "state", TIMING_FILE);
    const timing = existsSync(timingFile)
      ? readFileSync(timingFile, "utf8")
          .trim()
          .split("\n")
          .map((line) => JSON.parse(line))
      : [];
    return { output: JSON.parse(result.stdout), spawns, timing };
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
};

const preTool = (name, args, modelName = "gemini-4-neon-xhigh") => ({
  hookEventName: "PreToolUse",
  cwd: f.worktree,
  modelName,
  toolCall: { id: `cost-${name}`, name, args },
});

const everyPreTool = () => [
  {},
  preTool("read_file", { Path: join(f.worktree, "docs/notes.md") }),
  preTool("run_command", { CommandLine: "echo ok", Cwd: f.worktree }),
  preTool("edit_file", { Path: join(f.worktree, "docs/notes.md") }),
  preTool(
    "edit_file",
    { Path: join(f.worktree, "docs/notes.md") },
    "gemini-4-neon-medium",
  ),
];

test("Antigravity hooks start at most one git process however many worktrees exist", () => {
  const measure = () => {
    const counts = everyPreTool().map((input) => {
      const { spawns } = countedDispatch("PreToolUse", input);
      assert.ok(
        spawns.every((argv) => argv.includes("--show-toplevel")),
        JSON.stringify(spawns),
      );
      return spawns.length;
    });
    const post = countedDispatch("PostToolUse", {
      hookEventName: "PostToolUse",
      toolCall: { id: "cost-post", name: "read_file", args: {} },
    });
    assert.deepEqual(post.output, {});
    return [...counts, post.spawns.length];
  };
  const few = measure();
  for (let index = 0; index < 12; index += 1)
    git(
      f.root,
      "worktree",
      "add",
      "--quiet",
      "-b",
      `crowd-${index}`,
      join(f.base, `crowd-${index}`),
    );
  const many = measure();
  assert.deepEqual(few, [1, 1, 1, 1, 1, 0]);
  assert.deepEqual(many, few);
});

test("PostToolUse output does not depend on the session", () => {
  const outside = countedDispatch(
    "PostToolUse",
    { hookEventName: "PostToolUse", toolCall: { id: "x", name: "y" } },
    f.outside,
  );
  assert.deepEqual(outside.output, {});
  assert.deepEqual(outside.spawns, []);
  const mismatch = countedDispatch(
    "PostToolUse",
    { hookEventName: "PreToolUse", toolCall: { id: "x", name: "y" } },
    f.worktree,
  );
  assert.equal(mismatch.output.decision, "deny");
  assert.match(mismatch.output.reason, /이벤트 불일치/u);
});

const branchSetups = {
  feature: () => {},
  ambiguous: (root, branch) => git(root, "tag", branch),
  detached: (root) => git(root, "switch", "--quiet", "--detach"),
  review: (root, branch) =>
    git(root, "switch", "--quiet", "-c", `review/${branch}`),
};

const markerSetups = {
  none: () => {},
  implementer: (gitdir) =>
    writeFileSync(join(gitdir, IMPLEMENTER_MARKER), "implementer\n"),
  reviewer: (gitdir) =>
    writeFileSync(join(gitdir, IMPLEMENTER_MARKER), "reviewer\n"),
};

const inputsFor = (cwd) =>
  ["gemini-4-neon-xhigh", "gemini-4-neon-high", "gemini-4-neon-medium"].flatMap(
    (modelName) => [
      {
        hookEventName: "PreToolUse",
        cwd,
        modelName,
        toolCall: {
          id: "same-1",
          name: "edit_file",
          args: { Path: join(cwd, "docs/notes.md") },
        },
      },
      {
        hookEventName: "PreToolUse",
        cwd,
        modelName,
        toolCall: {
          id: "same-2",
          name: "run_command",
          args: { CommandLine: "git commit -m x", Cwd: cwd },
        },
      },
      {
        hookEventName: "Stop",
        cwd,
        modelName,
        terminationReason: "NO_TOOL_CALL",
      },
    ],
  );

test("facts read from files give the same verdicts as facts read through git", () => {
  for (const [branchName, setBranch] of Object.entries(branchSetups)) {
    for (const [markerName, setMarker] of Object.entries(markerSetups)) {
      const branch = `same-${branchName}-${markerName}`;
      const tree = join(f.base, branch);
      git(f.root, "worktree", "add", "--quiet", "-b", branch, tree);
      setBranch(tree, branch);
      const session = sessionProject(tree);
      setMarker(session.gitdir);
      for (const input of inputsFor(tree)) {
        const event = input.hookEventName;
        const viaFiles = dispatchEvent(
          input,
          session,
          () => {},
          { ...sessionFacts(session), threadId: "mcp:launch:same" },
          event,
        );
        const viaGit = dispatchEvent(
          input,
          session,
          () => {},
          { ...switchedFacts(session), threadId: "mcp:launch:same" },
          event,
        );
        assert.deepEqual(
          viaFiles,
          viaGit,
          `${branchName} ${markerName} ${input.modelName} ${event}`,
        );
      }
      git(f.root, "worktree", "remove", "--force", tree);
    }
  }
});

test("slow-hook records separate child process time from the hook's own work", () => {
  const { timing } = countedDispatch(
    "PreToolUse",
    preTool("read_file", { Path: join(f.worktree, "docs/notes.md") }),
  );
  assert.equal(timing.length, 1);
  const [record] = timing;
  assert.equal(record.hook, "antigravity");
  assert.equal(record.children, 1);
  const children = record.steps.filter((step) => step.kind === STEP_KIND.child);
  assert.deepEqual(
    children.map((step) => step.label),
    ["git rev-parse"],
  );
  assert.equal(record.childMs, children[0].ms);
  assert.ok(Number.isInteger(record.bootMs) && record.bootMs >= 0);
  assert.deepEqual(
    record.steps
      .filter((step) => step.kind === undefined)
      .map((step) => step.label),
    ["session", "decide"],
  );
  const post = countedDispatch("PostToolUse", {
    hookEventName: "PostToolUse",
    toolCall: { id: "timing-post", name: "read_file", args: {} },
  });
  assert.equal(post.timing[0].children, 0);
  assert.equal(post.timing[0].childMs, 0);
});
