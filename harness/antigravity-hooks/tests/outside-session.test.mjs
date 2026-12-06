import { strict as assert } from "node:assert";
import { execFileSync, spawnSync } from "node:child_process";
import {
  appendFileSync,
  cpSync,
  mkdirSync,
  rmSync,
  symlinkSync,
} from "node:fs";
import { join } from "node:path";
import { after, test } from "node:test";
import { IMPLEMENTER_MARKER } from "../adapter.mjs";
import { toolSession } from "../dispatch.mjs";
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
const common = execFileSync(
  "git",
  ["-C", f.root, "rev-parse", "--path-format=absolute", "--git-common-dir"],
  { encoding: "utf8", env: gitEnvironment() },
).trim();
const botHome = join(f.outside, "bot-home");
mkdirSync(join(botHome, "memory"), { recursive: true });
appendFileSync(join(linked, "docs/notes.md"), "worker change\n");
const markerDirectory = join(
  common,
  "worktrees/dir-marker",
  IMPLEMENTER_MARKER,
);
mkdirSync(markerDirectory, { recursive: true });
symlinkSync(join(linked, "crates"), join(botHome, "link"));

after(() => rmSync(f.base, { recursive: true, force: true }));

const workspaces = [botHome, linked];

const runCli = (event, input, cwd = hookDir) => {
  const env = {
    ...process.env,
    STOCK_COPILOT_HARNESS_STATE: join(f.base, "state"),
  };
  delete env.T3CODE_THREAD_ID;
  return spawnSync(
    process.execPath,
    [join(repoRoot, "harness/antigravity-hooks/dispatch.mjs"), event],
    {
      cwd,
      input: JSON.stringify({ hookEventName: event, ...input }),
      encoding: "utf8",
      env,
    },
  );
};

const botTool = (name, args, extra = {}) =>
  runCli("PreToolUse", {
    cwd: botHome,
    workspacePaths: workspaces,
    modelName: "gemini-4-carbon-high",
    toolCall: { id: `bot-${name}`, name, args },
    ...extra,
  });

const decisionOf = (result) => {
  assert.equal(result.status, 0, result.stderr);
  return JSON.parse(result.stdout.trim()).decision;
};

test("a session rooted outside the repository is recognised only when Antigravity lists both folders as workspaces", () => {
  assert.equal(
    toolSession({ cwd: botHome, workspacePaths: workspaces }, hookDir)
      .outsideCwd,
    botHome,
  );
  assert.equal(toolSession({ cwd: botHome }, hookDir).outsideCwd, undefined);
  assert.equal(
    toolSession({ cwd: botHome, workspacePaths: [botHome] }, hookDir)
      .outsideCwd,
    undefined,
  );
  assert.equal(
    toolSession({ cwd: botHome, workspacePaths: [linked] }, hookDir).outsideCwd,
    undefined,
  );
  assert.equal(
    toolSession({ cwd: botHome, workspacePaths: "nope" }, hookDir).outsideCwd,
    undefined,
  );
  assert.equal(
    toolSession(
      { cwd: join(f.outside, "missing"), workspacePaths: workspaces },
      hookDir,
    ).outsideCwd,
    undefined,
  );
  assert.equal(
    toolSession({ cwd: linked, workspacePaths: [linked, botHome] }, hookDir)
      .outsideCwd,
    undefined,
  );
});

test("the bot session can run orca, gh and git commands and read its own files", () => {
  for (const command of [
    '"${ORCA_CLI_COMMAND:-orca}" bot work list',
    "orca orchestration worker-show --dispatch ctx_1",
    "gh pr view 34 --json state",
    `git -C ${linked} status --short`,
    `git -C ${linked} merge --no-ff orca/linked -m merge`,
    'd=$(mktemp -d) && printf x > "$d/spec.md"',
  ]) {
    assert.equal(
      decisionOf(botTool("run_command", { CommandLine: command })),
      "allow",
      command,
    );
  }
  assert.equal(
    decisionOf(botTool("read_file", { Path: join(botHome, "MEMORY.md") })),
    "allow",
  );
  assert.equal(
    decisionOf(botTool("read_file", { Path: join(linked, "docs/notes.md") })),
    "allow",
  );
  assert.equal(decisionOf(botTool("update_steps", { steps: [] })), "allow");
});

test("the bot session writes its own memory and the implementer marker but no repository file", () => {
  assert.equal(
    decisionOf(
      botTool("write_file", {
        Path: join(botHome, "memory/note.md"),
        Content: "x",
      }),
    ),
    "allow",
  );
  assert.equal(
    decisionOf(
      botTool("run_command", { CommandLine: "echo x >> memory/note.md" }),
    ),
    "allow",
  );
  assert.equal(
    decisionOf(
      botTool("run_command", {
        CommandLine: `cd ${linked} && echo x > ${botHome}/memory/note.md`,
      }),
    ),
    "allow",
  );
  assert.equal(
    decisionOf(
      botTool("run_command", { CommandLine: `rm -rf ${botHome}/cache` }),
    ),
    "allow",
  );
  for (const command of [
    `rm -rf ${botHome}/cache/*`,
    `chmod +x ${botHome}/run.sh`,
    `find ${botHome} -name x -delete`,
    `tar -xf ${botHome}/a.tar -C ${botHome}/out`,
    `tar -xf ${botHome}/a.tar -C${botHome}/out`,
    `unzip ${botHome}/a.zip -d${botHome}/out`,
    `patch -d${botHome} -p1 -i ${botHome}/p`,
    `cp ${linked}/docs/notes.md ${botHome}/copy.md`,
    `ln -s ${botHome}/a ${botHome}/b`,
  ]) {
    assert.equal(
      decisionOf(botTool("run_command", { CommandLine: command })),
      "allow",
      command,
    );
  }
  const marker = join(common, "worktrees/linked-worker", IMPLEMENTER_MARKER);
  assert.equal(
    decisionOf(
      botTool("write_file", { Path: marker, Content: "implementer\n" }),
    ),
    "allow",
  );
  assert.equal(
    decisionOf(
      botTool("run_command", { CommandLine: `printf implementer > ${marker}` }),
    ),
    "allow",
  );
  assert.equal(
    decisionOf(
      botTool("run_command", {
        CommandLine: `printf implementer | tee ${marker}`,
      }),
    ),
    "allow",
  );
  for (const [name, args] of [
    ["write_file", { Path: join(linked, "docs/notes.md"), Content: "x" }],
    [
      "edit_file",
      { Path: join(f.root, "crates/domain/src/lib.rs"), Replacement: "x" },
    ],
    ["write_file", { Path: join(linked, ".agents/hooks.json"), Content: "{}" }],
    ["write_file", { Path: join(common, "config"), Content: "x" }],
    ["write_file", { Path: join(common, "hooks/pre-commit"), Content: "x" }],
    [
      "write_file",
      {
        Path: join(common, "worktrees/linked-worker", IMPLEMENTER_MARKER, "x"),
        Content: "x",
      },
    ],
    [
      "write_file",
      {
        Path: join(common, "worktrees/linked-worker/../../config"),
        Content: "x",
      },
    ],
    ["run_command", { CommandLine: `echo x > ${linked}/docs/notes.md` }],
    [
      "run_command",
      { CommandLine: `cd ${linked} && sed -i '' s/a/b/ docs/notes.md` },
    ],
    ["run_command", { CommandLine: "touch new.txt", Cwd: linked }],
    [
      "run_command",
      { CommandLine: `bash -c 'cp /dev/null ${f.root}/justfile'` },
    ],
    ["run_command", { CommandLine: `rm -rf ${linked}/docs` }],
    ["run_command", { CommandLine: `echo x > ${common}/hooks/pre-commit` }],
    [
      "run_command",
      {
        CommandLine: `cd ${linked}; cd ${linked}/missing; touch docs/notes.md`,
      },
    ],
    [
      "run_command",
      {
        CommandLine: `cd ${linked}; echo "$(touch docs/notes.md)"; cd ${botHome}`,
      },
    ],
    [
      "run_command",
      {
        CommandLine: `cd ${botHome}; echo "$(touch notes.md)"; cd ${linked}`,
      },
    ],
    ["run_command", { CommandLine: "echo x > ~nobody-else/notes.md" }],
    ["run_command", { CommandLine: `mkdir -p ${markerDirectory}` }],
    [
      "run_command",
      {
        CommandLine: `mkdir ${join(common, "worktrees/fresh", IMPLEMENTER_MARKER)}`,
      },
    ],
    ["run_command", { CommandLine: `ln -s /etc/hosts ${markerDirectory}` }],
    ["run_command", { CommandLine: `cp /etc/hosts ${markerDirectory}` }],
    ["write_file", { Path: markerDirectory, Content: "implementer" }],
    ["write_file", { Path: `${botHome}/link/../docs/notes.md`, Content: "x" }],
    [
      "run_command",
      { CommandLine: `printf x > ${botHome}/link/../docs/notes.md` },
    ],
    [
      "run_command",
      { CommandLine: `cd ${linked}; (cd ${botHome}); touch docs/notes.md` },
    ],
    [
      "run_command",
      { CommandLine: `eval 'cd ${linked}'; touch docs/notes.md` },
    ],
    [
      "run_command",
      {
        CommandLine: `cd ${linked}; false && cd ${botHome}; touch docs/notes.md`,
      },
    ],
    ["run_command", { CommandLine: `rm -rf ${f.base}` }],
    ["run_command", { CommandLine: `mv ${f.root} ${f.outside}/moved` }],
    ["run_command", { CommandLine: `rm -rf ${linked}/*` }],
    ["run_command", { CommandLine: `rm -rf ${linked}/crates/*` }],
    ["run_command", { CommandLine: `cp /etc/hosts ${linked}/docs/*.md` }],
    ["run_command", { CommandLine: `echo x > ${linked}/docs/n*.md` }],
    ["run_command", { CommandLine: `tar -xf ${botHome}/a.tar -C ${linked}` }],
    ["run_command", { CommandLine: `unzip ${botHome}/a.zip -d ${linked}` }],
    ["run_command", { CommandLine: `tar -xf ${botHome}/a.tar -C${linked}` }],
    ["run_command", { CommandLine: `tar -xC${linked} -f ${botHome}/a.tar` }],
    ["run_command", { CommandLine: `unzip ${botHome}/a.zip -d${linked}` }],
    ["run_command", { CommandLine: `patch -d${linked} -p1 -i ${botHome}/p` }],
    ["run_command", { CommandLine: `rm -rf ${f.base}/linked-worker*` }],
    ["run_command", { CommandLine: `rm -rf ${f.root}*` }],
    [
      "run_command",
      { CommandLine: `patch ${linked}/docs/notes.md ${botHome}/p` },
    ],
    ["run_command", { CommandLine: `chmod 000 ${linked}/docs/notes.md` }],
    ["run_command", { CommandLine: `find ${linked} -name x -delete` }],
    ["run_command", { CommandLine: `find ${linked}/docs -exec rm {} +` }],
    [
      "run_command",
      {
        CommandLine: `rsync --remove-source-files ${linked}/docs/notes.md ${botHome}/`,
      },
    ],
    ["run_command", { CommandLine: `ln ${linked}/docs/notes.md ${botHome}/h` }],
    [
      "run_command",
      { CommandLine: `link ${linked}/docs/notes.md ${botHome}/h` },
    ],
    [
      "run_command",
      { CommandLine: `cp -l ${linked}/docs/notes.md ${botHome}/h` },
    ],
    [
      "run_command",
      { CommandLine: `x=c; \${x}d ${linked}; touch docs/notes.md` },
    ],
    [
      "run_command",
      { CommandLine: `eval "c""d ${linked}"; touch docs/notes.md` },
    ],
    [
      "run_command",
      { CommandLine: `. ${botHome}/env.sh; touch docs/notes.md` },
    ],
    [
      "run_command",
      { CommandLine: `cd ${linked} && patch -p1 < ${botHome}/p` },
    ],
    [
      "run_command",
      { CommandLine: `cd ${linked} && tar -xf ${botHome}/a.tar` },
    ],
    [
      "run_command",
      {
        CommandLine: `cp -R ${botHome}/memory ${join(common, "worktrees/copied", IMPLEMENTER_MARKER)}`,
      },
    ],
    [
      "run_command",
      {
        CommandLine: `touch ${join(common, "worktrees/touched", IMPLEMENTER_MARKER)}`,
      },
    ],
  ]) {
    const result = botTool(name, args);
    assert.equal(decisionOf(result), "deny", JSON.stringify(args));
    assert.match(result.stdout, /outside-session-write/u);
  }
});

test("a malformed tool working directory in the bot session is refused", () => {
  assert.equal(
    decisionOf(
      botTool("run_command", {
        CommandLine: "ls",
        Cwd: join(f.outside, "missing"),
      }),
    ),
    "deny",
  );
  assert.equal(
    decisionOf(botTool("run_command", { CommandLine: "ls", Cwd: 7 })),
    "deny",
  );
});

test("the bot session can end its turn while a mounted worker worktree has changes", () => {
  const stop = {
    cwd: botHome,
    workspacePaths: workspaces,
    modelName: "gemini-4-carbon-high",
    terminationReason: "NO_TOOL_CALL",
    fullyIdle: true,
    executionNum: 0,
  };
  assert.equal(decisionOf(runCli("Stop", stop)), "allow");
  assert.equal(
    decisionOf(runCli("Stop", { ...stop, workspacePaths: undefined })),
    "continue",
  );
  assert.equal(
    decisionOf(
      runCli("Stop", { ...stop, cwd: linked, workspacePaths: [linked] }),
    ),
    "continue",
  );
});

test("a worker session inside a worktree keeps the earlier guards even when the bot folder is also a workspace", () => {
  const worker = (args, name = "write_file") =>
    runCli("PreToolUse", {
      cwd: linked,
      workspacePaths: [linked, botHome],
      modelName: "gemini-4-neon-high",
      toolCall: { id: "worker", name, args },
    });
  assert.equal(
    decisionOf(worker({ Path: join(linked, "docs/notes.md"), Content: "x" })),
    "deny",
  );
  assert.equal(
    decisionOf(worker({ Path: join(botHome, "memory/note.md"), Content: "x" })),
    "deny",
  );
  const outsideCwd = worker({ CommandLine: "ls", Cwd: botHome }, "run_command");
  assert.equal(decisionOf(outsideCwd), "deny");
  assert.match(outsideCwd.stdout, /세션 작업 사본 밖/u);
  const homeGlob = worker({ CommandLine: "echo x > ~/zz*" }, "run_command");
  assert.equal(decisionOf(homeGlob), "deny");
  assert.match(homeGlob.stdout, /dynamic-target/u);
  assert.doesNotMatch(homeGlob.stdout, /outside-worktree-write/u);
});
