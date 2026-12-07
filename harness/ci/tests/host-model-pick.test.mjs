import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../test-temp.mjs";
import {
  MODEL_MATRIX,
  ROLE_MARKER_FILE,
  clearRole,
  detectAgent,
  detectHost,
  markImplementer,
  pickModel,
  runCli,
  showRole,
} from "../../host/model-pick.mjs";

const runGit = (cwd, args) => {
  const result = spawnSync("git", ["-C", cwd, ...args], {
    encoding: "utf8",
    env: {
      ...process.env,
      GIT_AUTHOR_NAME: "Test",
      GIT_AUTHOR_EMAIL: "test@example.com",
      GIT_COMMITTER_NAME: "Test",
      GIT_COMMITTER_EMAIL: "test@example.com",
      GIT_CONFIG_GLOBAL: "/dev/null",
      GIT_CONFIG_NOSYSTEM: "1",
    },
  });
  assert.equal(
    result.status,
    0,
    `git ${args.join(" ")} failed: ${result.stderr}`,
  );
  return result.stdout.trim();
};

const makeTempRepo = () => {
  const base = mkdtempSync(join(tmpdir(), "host-model-pick-"));
  const main = join(base, "repo");
  mkdirSync(main, { recursive: true });
  runGit(main, ["init", "-b", "master"]);
  writeFileSync(join(main, "README.md"), "probe\n");
  runGit(main, ["add", "README.md"]);
  runGit(main, ["commit", "-m", "initial"]);
  return { base, main };
};

test("MODEL_MATRIX maps coordinator and worker tiers for antigravity, claude, and codex", () => {
  assert.equal(
    pickModel({ role: "coordinator", agent: "antigravity", env: {} }).model,
    "gemini-4-carbon-high",
  );
  for (const role of ["implementer", "reviewer", "critic"]) {
    const picked = pickModel({ role, agent: "antigravity", env: {} });
    assert.equal(picked.model, "gemini-4-neon-high");
    assert.equal(picked.effort, "high");
    assert.deepEqual(picked.cliArgs, [
      "--model",
      "gemini-4-neon-high",
      "--effort",
      "high",
    ]);
  }

  const claudeCoord = pickModel({
    role: "coordinator",
    agent: "claude",
    env: {},
  });
  assert.equal(claudeCoord.model, "fable");
  assert.equal(claudeCoord.canonicalModel, "claude-fable-5-2");
  for (const role of ["implementer", "reviewer", "critic"]) {
    const picked = pickModel({ role, agent: "claude", env: {} });
    assert.equal(picked.model, "opus");
    assert.deepEqual(picked.cliArgs, ["--model", "opus", "--effort", "high"]);
  }

  assert.equal(
    pickModel({ role: "coordinator", agent: "codex", env: {} }).model,
    "gpt-6.2-sol",
  );
  for (const role of ["implementer", "reviewer", "critic"]) {
    const picked = pickModel({ role, agent: "codex", env: {} });
    assert.equal(picked.model, "gpt-6.2-astra");
    assert.deepEqual(picked.cliArgs, [
      "--model",
      "gpt-6.2-astra",
      "--effort",
      "high",
    ]);
  }
  assert.deepEqual(Object.keys(MODEL_MATRIX).sort(), [
    "antigravity",
    "claude",
    "codex",
  ]);
});

test("detectHost and detectAgent inspect environment variables and installed CLIs", () => {
  assert.deepEqual(detectHost({ ORCA_SESSION_ID: "orca-1" }), {
    host: "orca",
    source: "env:ORCA_*",
  });
  assert.deepEqual(detectHost({ CLAUDE_CODE: "1" }), {
    host: "claude",
    source: "env:CLAUDE_*",
  });
  assert.deepEqual(detectHost({ CODEX_SANDBOX: "seatbelt" }), {
    host: "codex",
    source: "env:CODEX_*",
  });
  assert.deepEqual(detectHost({}), { host: "terminal", source: "default" });

  assert.deepEqual(
    detectAgent({}, (cmd) => cmd === "agy"),
    { agent: "antigravity", source: "cli:agy" },
  );
  assert.deepEqual(
    detectAgent({}, (cmd) => cmd === "codex"),
    { agent: "codex", source: "cli:codex" },
  );
  assert.deepEqual(
    detectAgent({}, () => false),
    { agent: "claude", source: "fallback" },
  );

  const orcaWithCodexCli = pickModel({
    role: "implementer",
    env: { ORCA_SESSION_ID: "s-1" },
    probeCli: (cmd) => cmd === "codex",
  });
  assert.equal(orcaWithCodexCli.host, "orca");
  assert.equal(orcaWithCodexCli.agent, "codex");
  assert.equal(orcaWithCodexCli.model, "gpt-6.2-astra");
  assert.equal(orcaWithCodexCli.cargoBuildJobs, "4");

  const ciPicked = pickModel({
    role: "implementer",
    agent: "claude",
    env: { CI: "true" },
  });
  assert.equal(ciPicked.cargoBuildJobs, null);

  const hostInferred = pickModel({
    role: "coordinator",
    host: "codex",
    env: {},
  });
  assert.equal(hostInferred.agent, "codex");
  assert.equal(hostInferred.model, "gpt-6.2-sol");
});

test("CLI prints JSON and text outputs and rejects unknown options", () => {
  const jsonRun = runCli(
    ["pick", "--role", "reviewer", "--agent", "claude", "--format", "json"],
    { env: {}, probeCli: () => false },
  );
  assert.equal(jsonRun.status, 0, jsonRun.stderr);
  const parsed = JSON.parse(jsonRun.stdout);
  assert.equal(parsed.role, "reviewer");
  assert.equal(parsed.model, "opus");

  const matrixRun = runCli(["matrix", "--format", "text"], { env: {} });
  assert.equal(matrixRun.status, 0, matrixRun.stderr);
  assert.match(
    matrixRun.stdout,
    /antigravity\tcoordinator\tgemini-4-carbon-high/u,
  );
  assert.match(
    matrixRun.stdout,
    /claude\tcoordinator\tfable\tclaude-fable-5-2/u,
  );
  assert.match(matrixRun.stdout, /codex\timplementer\tgpt-6\.2-astra/u);

  const badRole = runCli(["pick", "--role", "wizard"], { env: {} });
  assert.equal(badRole.status, 1);
  assert.match(badRole.stderr, /알 수 없는 역할/u);

  const badFormat = runCli(["pick", "--format", "yaml"], { env: {} });
  assert.equal(badFormat.status, 2);
});

test("mark-implementer writes exact newline-free marker on valid worktree and clear-role removes it", () => {
  const { base, main } = makeTempRepo();
  try {
    const featureTree = join(base, "wt-feature");
    runGit(main, ["worktree", "add", "-b", "feat/sample", featureTree]);

    const before = showRole(featureTree);
    assert.equal(before.role, null);
    assert.equal(before.isMainWorktree, false);
    assert.equal(before.branch, "feat/sample");

    const marked = markImplementer(featureTree);
    assert.equal(marked.role, "implementer");
    assert.equal(readFileSync(marked.markerPath, "utf8"), "implementer");
    assert.equal(showRole(featureTree).role, "implementer");

    const cliShow = runCli([
      "role-mark",
      "show-role",
      featureTree,
      "--format",
      "json",
    ]);
    assert.equal(cliShow.status, 0, cliShow.stderr);
    assert.equal(JSON.parse(cliShow.stdout).role, "implementer");

    const cleared = clearRole(featureTree);
    assert.equal(cleared.removed, true);
    assert.equal(existsSync(marked.markerPath), false);

    const clearedAgain = clearRole(featureTree);
    assert.equal(clearedAgain.removed, false);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("mark-implementer refuses primary checkout, protected branches, detached HEAD, t3 worktrees, and symlinks", () => {
  const { base, main } = makeTempRepo();
  try {
    assert.throws(
      () => markImplementer(main),
      /주 작업 사본에는 implementer 역할을 표시할 수 없다/u,
    );

    const mergeTree = join(base, "wt-merge");
    runGit(main, [
      "worktree",
      "add",
      "-b",
      "merge/TRAIN-1-0123456789ab",
      mergeTree,
    ]);
    assert.throws(
      () => markImplementer(mergeTree),
      /merge\/TRAIN-1-0123456789ab에는 implementer 역할을 표시할 수 없다/u,
    );

    const reviewTree = join(base, "wt-review");
    runGit(main, ["worktree", "add", "-b", "review/pr-10", reviewTree]);
    assert.throws(
      () => markImplementer(reviewTree),
      /review\/pr-10에는 implementer 역할을 표시할 수 없다/u,
    );

    const detachedTree = join(base, "wt-detached");
    runGit(main, ["worktree", "add", "--detach", detachedTree, "HEAD"]);
    assert.throws(
      () => markImplementer(detachedTree),
      /detached HEAD 작업 사본에는 implementer 역할을 표시할 수 없다/u,
    );

    const t3Tree = join(base, "t3-01234567-worker");
    runGit(main, ["worktree", "add", "-b", "feat/t3-path", t3Tree]);
    assert.throws(() => markImplementer(t3Tree), /위임 작업 사본/u);

    const symlinkTree = join(base, "wt-symlink");
    runGit(main, ["worktree", "add", "-b", "feat/symlink-check", symlinkTree]);
    const gitDir = runGit(symlinkTree, ["rev-parse", "--absolute-git-dir"]);
    symlinkSync(join(base, "outside"), join(gitDir, ROLE_MARKER_FILE));
    assert.throws(
      () => markImplementer(symlinkTree),
      /일반 파일이 아니다\(symlink\)/u,
    );

    assert.throws(
      () => clearRole(main),
      /주 작업 사본에는 implementer 역할을 표시하거나 제거할 수 없다/u,
    );
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("mark-implementer and clear-role reject forged gitdir outside commonDir/worktrees and unregistered worktrees", () => {
  const { base, main } = makeTempRepo();
  try {
    const forgedDir = join(base, "forged-wt");
    const fakeGitDir = join(base, "fake-gitdir");
    mkdirSync(forgedDir, { recursive: true });
    mkdirSync(fakeGitDir, { recursive: true });
    writeFileSync(join(fakeGitDir, "HEAD"), "ref: refs/heads/feat/forged\n");
    writeFileSync(join(fakeGitDir, "commondir"), `${join(main, ".git")}\n`);
    writeFileSync(join(forgedDir, ".git"), `gitdir: ${fakeGitDir}\n`);

    assert.throws(
      () => markImplementer(forgedDir),
      /등록된 연결 작업 사본 gitdir.*밖 경로는 허용하지 않는다/u,
    );
    assert.throws(
      () => clearRole(forgedDir),
      /등록된 연결 작업 사본 gitdir.*밖 경로는 허용하지 않는다/u,
    );
    assert.equal(existsSync(join(fakeGitDir, ROLE_MARKER_FILE)), false);

    const realWt = join(base, "wt-real");
    runGit(main, ["worktree", "add", "-b", "feat/real-wt", realWt]);
    const realGitDir = runGit(realWt, ["rev-parse", "--absolute-git-dir"]);
    const imposterDir = join(base, "imposter-wt");
    mkdirSync(imposterDir, { recursive: true });
    writeFileSync(join(imposterDir, ".git"), `gitdir: ${realGitDir}\n`);

    assert.throws(
      () => markImplementer(imposterDir),
      /git worktree list에 등록된 연결 작업 사본과 일치하지 않는다/u,
    );
    assert.throws(
      () => clearRole(imposterDir),
      /git worktree list에 등록된 연결 작업 사본과 일치하지 않는다/u,
    );
    assert.equal(existsSync(join(realGitDir, ROLE_MARKER_FILE)), false);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});
