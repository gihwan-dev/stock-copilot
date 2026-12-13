import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../test-temp.mjs";
import {
  REQUIRED_CHECKS,
  buildPreflight,
  computeApproveBranch,
  computeMergeBranch,
  computeReleaseBranch,
  runCli,
  syncMainCheckout,
} from "../../workflow/merge-train.mjs";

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

const makeRepoWithRemote = () => {
  const base = mkdtempSync(join(tmpdir(), "merge-train-"));
  const remote = join(base, "origin.git");
  const main = join(base, "main");
  const worker = join(base, "worker");
  mkdirSync(remote, { recursive: true });
  mkdirSync(main, { recursive: true });
  runGit(remote, ["init", "--bare", "-b", "master"]);
  runGit(main, ["init", "-b", "master"]);
  runGit(main, ["remote", "add", "origin", remote]);
  writeFileSync(join(main, "lib.rs"), "fn main() {}\n");
  runGit(main, ["add", "lib.rs"]);
  runGit(main, ["commit", "-m", "initial"]);
  runGit(main, ["push", "-u", "origin", "master"]);
  runGit(main, ["worktree", "add", "-b", "feat/work", worker]);
  return { base, remote, main, worker };
};

test("computeMergeBranch builds cache-restorable merge/<ID>-<SHA12> name and rejects invalid IDs", () => {
  const sha = "f94d91ad4caaf90f564663aae7638ca7b6171e5c";
  const info = computeMergeBranch("TRAIN-8", sha);
  assert.equal(info.branch, "merge/TRAIN-8-f94d91ad4caa");
  assert.equal(info.fullRef, "refs/heads/merge/TRAIN-8-f94d91ad4caa");
  assert.equal(info.cacheRestoreEligible, true);
  assert.equal(
    info.pushCommand,
    `git push origin ${sha}:refs/heads/merge/TRAIN-8-f94d91ad4caa`,
  );
  assert.deepEqual(info.requiredChecks, REQUIRED_CHECKS);

  assert.throws(
    () => computeMergeBranch("approve-TRAIN-8", sha),
    /approve-로 시작할 수 없다/u,
  );
  assert.throws(
    () => computeMergeBranch("../bad", sha),
    /유효하지 않은 병합 ID/u,
  );

  const approve = computeApproveBranch("TRAIN-8");
  assert.equal(approve.branch, "merge/approve-TRAIN-8");

  assert.throws(
    () => computeApproveBranch("approve-TRAIN-8"),
    /승인 ID는 approve-로 시작할 수 없다/u,
  );
});

test("buildPreflight outputs deprecated approvals.toml notice, merge-head bundle flow, and CARGO_BUILD_JOBS=4", () => {
  const { base, main, worker } = makeRepoWithRemote();
  try {
    writeFileSync(join(worker, "lib.rs"), "fn main() { let _ = 1; }\n");
    runGit(worker, ["add", "lib.rs"]);
    runGit(worker, ["commit", "-m", "change rust"]);

    const plan = buildPreflight({
      id: "TRAIN-9",
      base: "origin/master",
      target: "HEAD",
      root: worker,
      env: {},
    });
    assert.equal(plan.approvalsTomlDeprecated, true);
    assert.equal(plan.cargoBuildJobs, "4");
    assert.deepEqual(plan.changedRustFiles, ["lib.rs"]);
    assert.equal(plan.approveBranch, "merge/approve-TRAIN-9");
    assert.equal(plan.testDiffSteps.length, 5);
    assert.match(
      plan.testDiffSteps[0].command,
      /CARGO_BUILD_JOBS=4 .*test-diff-bundle draft TRAIN-9 .* --mode merge-head/u,
    );
    assert.match(
      plan.testDiffSteps[3].command,
      /test-diff-bundle message harness\/test-diff\/bundles\/TRAIN-9\.toml/u,
    );
    assert.match(
      plan.testDiffSteps[4].command,
      /xtask -- test-diff <승인커밋I>/u,
    );

    const retirePlan = buildPreflight({
      id: "TRAIN-10",
      base: "origin/master",
      target: "HEAD",
      retire: true,
      root: worker,
      env: { CI: "true" },
    });
    assert.equal(retirePlan.cargoBuildJobs, null);
    assert.match(
      retirePlan.testDiffSteps[0].command,
      /--mode merge-head --retire$/u,
    );
    assert.ok(
      !retirePlan.testDiffSteps[0].command.includes("CARGO_BUILD_JOBS=4"),
    );

    const cliRun = runCli(
      [
        "preflight",
        "--id",
        "TRAIN-9",
        "--repo",
        main,
        "--test-diff",
        "--format",
        "text",
      ],
      { env: {} },
    );
    assert.equal(cliRun.status, 0, cliRun.stderr);
    assert.match(cliRun.stdout, /approvals\.toml: deprecated/u);
    assert.match(cliRun.stdout, /CARGO_BUILD_JOBS=4/u);
    assert.match(
      cliRun.stdout,
      /git fetch origin master && node harness\/workflow\/merge-train\.mjs sync-main-checkout --apply/u,
    );

    assert.throws(
      () =>
        buildPreflight({
          id: "approve-TRAIN-9",
          base: "origin/master",
          target: "HEAD",
          root: worker,
          env: {},
        }),
      /승인 ID는 approve-로 시작할 수 없다/u,
    );
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("syncMainCheckout detects behind primary checkout, fast-forwards on --apply, and refuses dirty or non-master checkout", () => {
  const { base, main, worker } = makeRepoWithRemote();
  try {
    const initialCheck = syncMainCheckout(worker, { apply: false });
    assert.equal(initialCheck.state, "up-to-date");
    assert.equal(initialCheck.synced, true);

    writeFileSync(join(worker, "note.txt"), "advance\n");
    runGit(worker, ["add", "note.txt"]);
    runGit(worker, ["commit", "-m", "advance remote master"]);
    runGit(worker, ["push", "origin", "HEAD:refs/heads/master"]);
    runGit(main, ["fetch", "origin"]);

    const behindCheck = syncMainCheckout(worker, { apply: false });
    assert.equal(behindCheck.state, "behind");
    assert.equal(behindCheck.behind, 1);
    assert.equal(behindCheck.synced, false);

    const cliBehind = runCli([
      "sync-main-checkout",
      "--repo",
      worker,
      "--format",
      "json",
    ]);
    assert.equal(cliBehind.status, 1);
    const parsedBehind = JSON.parse(cliBehind.stdout);
    assert.equal(parsedBehind.state, "behind");
    assert.match(parsedBehind.fetchCommand, /git -C .* fetch origin master/u);
    assert.match(
      parsedBehind.command,
      /fetch origin master && git -C .* merge --ff-only origin\/master/u,
    );

    const cliBehindText = runCli([
      "sync-main-checkout",
      "--repo",
      worker,
      "--format",
      "text",
    ]);
    assert.equal(cliBehindText.status, 1);
    assert.match(
      cliBehindText.stdout,
      /preflightFetch: git -C .* fetch origin master/u,
    );

    writeFileSync(join(main, "dirty.txt"), "uncommitted\n");
    assert.throws(
      () => syncMainCheckout(worker, { apply: true }),
      /커밋되지 않은 변경이 있어 fast-forward를 중단한다/u,
    );
    rmSync(join(main, "dirty.txt"));

    const applied = syncMainCheckout(worker, { apply: true });
    assert.equal(applied.updated, true);
    assert.equal(applied.synced, true);
    assert.equal(applied.state, "up-to-date");
    assert.equal(applied.headSha, applied.remoteSha);

    runGit(main, ["checkout", "-b", "other-branch"]);
    assert.throws(
      () => syncMainCheckout(worker, { apply: true }),
      /주 작업 사본이 master 브랜치가 아니다/u,
    );
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("computeReleaseBranch builds ADR 0214 cache-eligible merge/release-<version>-<12sha> branch and rejects bad versions", () => {
  const sha = "a1b2c3d4e5f60123456789abcdef0123456789ab";
  const result = computeReleaseBranch("0.5.36", sha);
  assert.equal(result.id, "release-0.5.36");
  assert.equal(result.sha, sha);
  assert.equal(result.shortSha, "a1b2c3d4e5f6");
  assert.equal(result.branch, "merge/release-0.5.36-a1b2c3d4e5f6");
  assert.equal(result.cacheRestoreEligible, true);

  for (const bad of ["v0.5.36", "0.5", "0.5.36-beta", ""]) {
    assert.throws(
      () => computeReleaseBranch(bad, sha),
      /유효하지 않은 릴리스 버전/u,
    );
  }

  const cliOut = runCli(["release-branch", "0.5.36", sha, "--format", "json"]);
  assert.equal(cliOut.status, 0, cliOut.stderr);
  assert.deepEqual(JSON.parse(cliOut.stdout), result);
});
