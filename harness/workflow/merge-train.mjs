import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SHA_PREFIX_LENGTH, refProblem } from "../ci/build-cache.mjs";
import { cargoEnvPrefix, localBuildEnv } from "./local-env.mjs";

export const REQUIRED_CHECKS = [
  "linux",
  "merge-gate",
  "diff-mutants-verdict",
  "signatures",
];

const COMMIT_SHA = /^[0-9a-f]{40}$/u;

const TRAIN_ID = /^[A-Za-z0-9][A-Za-z0-9._-]*$/u;

const RELEASE_VERSION = /^\d+\.\d+\.\d+$/u;

const repoRoot = resolve(fileURLToPath(import.meta.url), "..", "..", "..");

const cleanGitEnv = (env = process.env) => {
  const scrubbed = localBuildEnv(env);
  for (const key of [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
  ]) {
    delete scrubbed[key];
  }
  return scrubbed;
};

const defaultRunGit = (cwd, args, env = process.env) =>
  spawnSync("git", ["--no-replace-objects", "-C", cwd, ...args], {
    encoding: "utf8",
    env: cleanGitEnv(env),
  });

const resolveCommitSha = (root, refOrSha, runGit = defaultRunGit) => {
  if (typeof refOrSha !== "string" || refOrSha.trim() === "") {
    throw new Error("커밋 SHA 또는 Git 참조가 필요하다");
  }
  const value = refOrSha.trim();
  if (COMMIT_SHA.test(value)) {
    return value;
  }
  const run = runGit(root, ["rev-parse", "--verify", `${value}^{commit}`]);
  if (run.status !== 0 || !COMMIT_SHA.test(run.stdout.trim())) {
    throw new Error(`커밋 SHA를 해석하지 못했다: ${value}`);
  }
  return run.stdout.trim();
};

export const computeMergeBranch = (
  id,
  shaOrRef,
  { root = repoRoot, runGit = defaultRunGit } = {},
) => {
  if (typeof id !== "string" || !TRAIN_ID.test(id)) {
    throw new Error(`유효하지 않은 병합 ID: ${id} (영문·숫자 시작, ._- 허용)`);
  }
  if (id.toLowerCase().startsWith("approve-")) {
    throw new Error(
      `병합 열차 브랜치 ID는 approve-로 시작할 수 없다: ${id} (승인 커밋 전용은 merge/approve-<ID>)`,
    );
  }
  const sha = resolveCommitSha(root, shaOrRef, runGit);
  const shortSha = sha.slice(0, SHA_PREFIX_LENGTH);
  const branch = `merge/${id}-${shortSha}`;
  const fullRef = `refs/heads/${branch}`;
  const cacheProblem = refProblem(fullRef, sha);
  if (cacheProblem !== undefined) {
    throw new Error(`캐시 복원 브랜치 규칙 위반: ${cacheProblem}`);
  }
  return {
    id,
    sha,
    shortSha,
    branch,
    fullRef,
    cacheRestoreEligible: true,
    pushCommand: `git push origin ${sha}:${fullRef}`,
    requiredChecks: [...REQUIRED_CHECKS],
  };
};

export const computeReleaseBranch = (version, shaOrRef, options = {}) => {
  if (typeof version !== "string" || !RELEASE_VERSION.test(version)) {
    throw new Error(`유효하지 않은 릴리스 버전: ${version} (x.y.z 형식 필요)`);
  }
  return computeMergeBranch(`release-${version}`, shaOrRef, options);
};

export const computeApproveBranch = (id) => {
  if (typeof id !== "string" || !TRAIN_ID.test(id)) {
    throw new Error(`유효하지 않은 승인 ID: ${id} (영문·숫자 시작, ._- 허용)`);
  }
  if (id.toLowerCase().startsWith("approve-")) {
    throw new Error(
      `승인 ID는 approve-로 시작할 수 없다: ${id} (merge/approve-<ID> 접두어가 자동 부착된다)`,
    );
  }
  const branch = `merge/approve-${id}`;
  return {
    id,
    branch,
    fullRef: `refs/heads/${branch}`,
  };
};

export const primaryWorktreePath = (root, runGit = defaultRunGit) => {
  const run = runGit(root, ["worktree", "list", "--porcelain"]);
  if (run.status !== 0) {
    throw new Error(
      `git worktree list 실패: ${(run.stderr || "").trim() || "알 수 없는 오류"}`,
    );
  }
  const firstLine = run.stdout
    .split("\n")
    .find((line) => line.startsWith("worktree "));
  if (firstLine === undefined) {
    throw new Error("주 작업 사본 경로를 찾지 못했다");
  }
  return firstLine.slice("worktree ".length).trim();
};

export const syncMainCheckout = (
  root = repoRoot,
  { apply = false, remoteRef = "origin/master", runGit = defaultRunGit } = {},
) => {
  const mainPath = primaryWorktreePath(root, runGit);
  const branchRun = runGit(mainPath, [
    "symbolic-ref",
    "--quiet",
    "--short",
    "HEAD",
  ]);
  const branch =
    branchRun.status === 0 && branchRun.stdout.trim() !== ""
      ? branchRun.stdout.trim()
      : null;
  const headSha = resolveCommitSha(mainPath, "HEAD", runGit);
  const remoteSha = resolveCommitSha(mainPath, remoteRef, runGit);
  const dirtyRun = runGit(mainPath, ["status", "--porcelain"]);
  if (dirtyRun.status !== 0) {
    throw new Error("주 작업 사본 git status 확인 실패");
  }
  const clean = dirtyRun.stdout.trim() === "";
  const countRun = runGit(mainPath, [
    "rev-list",
    "--left-right",
    "--count",
    `HEAD...${remoteSha}`,
  ]);
  if (countRun.status !== 0) {
    throw new Error(`ahead/behind 계산 실패: ${remoteRef}`);
  }
  const [aheadText, behindText] = countRun.stdout.trim().split(/\s+/u);
  const ahead = Number.parseInt(aheadText, 10);
  const behind = Number.parseInt(behindText, 10);
  const state =
    ahead === 0 && behind === 0
      ? "up-to-date"
      : ahead === 0 && behind > 0
        ? "behind"
        : ahead > 0 && behind === 0
          ? "ahead"
          : "diverged";

  const fetchCommand = remoteRef.includes("/")
    ? `git -C ${mainPath} fetch ${remoteRef.slice(0, remoteRef.indexOf("/"))} ${remoteRef.slice(remoteRef.indexOf("/") + 1)}`
    : `git -C ${mainPath} fetch origin`;

  if (!apply) {
    return {
      mainPath,
      branch,
      clean,
      headSha,
      remoteRef,
      remoteSha,
      ahead,
      behind,
      state,
      updated: false,
      synced: state === "up-to-date" && branch === "master",
      fetchCommand,
      command: `${fetchCommand} && git -C ${mainPath} merge --ff-only ${remoteRef}`,
    };
  }

  if (state === "up-to-date" && branch === "master") {
    return {
      mainPath,
      branch,
      clean,
      headSha,
      remoteRef,
      remoteSha,
      ahead,
      behind,
      state,
      updated: false,
      synced: true,
      fetchCommand,
      command: null,
    };
  }
  if (branch !== "master") {
    throw new Error(
      `주 작업 사본이 master 브랜치가 아니다 (현재: ${branch ?? "detached HEAD"})`,
    );
  }
  if (!clean) {
    throw new Error(
      `주 작업 사본에 커밋되지 않은 변경이 있어 fast-forward를 중단한다: ${mainPath}`,
    );
  }
  if (ahead > 0) {
    throw new Error(
      `주 작업 사본이 ${remoteRef}보다 ${ahead}커밋 앞서거나 갈라져 fast-forward할 수 없다`,
    );
  }
  const mergeRun = runGit(mainPath, ["merge", "--ff-only", remoteRef]);
  if (mergeRun.status !== 0) {
    throw new Error(
      `주 작업 사본 fast-forward 실패: ${(mergeRun.stderr || mergeRun.stdout || "").trim()}`,
    );
  }
  const newHeadSha = resolveCommitSha(mainPath, "HEAD", runGit);
  return {
    mainPath,
    branch,
    clean: true,
    headSha: newHeadSha,
    remoteRef,
    remoteSha,
    ahead: 0,
    behind: 0,
    state: "up-to-date",
    updated: true,
    synced: true,
    fetchCommand,
    command: `git -C ${mainPath} merge --ff-only ${remoteRef}`,
  };
};

const isRustFile = (path) => path.endsWith(".rs");

export const buildPreflight = ({
  id,
  base = "origin/master",
  target = "HEAD",
  mergeCommit,
  testDiff = false,
  retire = false,
  root = repoRoot,
  env = process.env,
  runGit = defaultRunGit,
} = {}) => {
  if (typeof id !== "string" || !TRAIN_ID.test(id)) {
    throw new Error(`유효하지 않은 병합 ID: ${id} (영문·숫자 시작, ._- 허용)`);
  }
  const baseSha = resolveCommitSha(root, base, runGit);
  const targetSha = resolveCommitSha(root, target, runGit);
  const diffRun = runGit(root, [
    "diff",
    "--name-only",
    `${baseSha}...${targetSha}`,
  ]);
  if (diffRun.status !== 0) {
    throw new Error(`변경 파일 목록을 읽지 못했다 (${baseSha}...${targetSha})`);
  }
  const changedFiles = diffRun.stdout
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");
  const changedRustFiles = changedFiles.filter(isRustFile);
  const bundlePath = `harness/test-diff/bundles/${id}.toml`;
  const approveBranch = computeApproveBranch(id);
  const prefix = cargoEnvPrefix(env);
  const mergeBranchInfo =
    mergeCommit !== undefined
      ? computeMergeBranch(id, mergeCommit, { root, runGit })
      : null;
  const includeTestDiffFlow = testDiff || retire || changedRustFiles.length > 0;
  const testDiffSteps = includeTestDiffFlow
    ? [
        {
          step: "draft-bundle",
          note: "approvals.toml 경로는 폐기되었다. 반드시 merge-head 승인 묶음을 생성한다",
          command: `${prefix}cargo run --locked --quiet --package xtask -- test-diff-bundle draft ${id} ${baseSha} ${targetSha} --mode merge-head${retire ? " --retire" : ""}`,
        },
        {
          step: "check-bundle",
          note: "생성·작성한 묶음을 기준·대상 SHA와 대조 검증한다",
          command: `${prefix}cargo run --locked --quiet --package xtask -- test-diff-bundle check ${bundlePath} ${baseSha} ${targetSha}`,
        },
        {
          step: "approve-commit-push",
          note: "origin/master 위에 묶음 파일만 담은 단일 부모 승인 커밋 I를 만들고 merge/approve-<ID>로 푸시해 빠른 승인 CI 통과 후 master를 I로 fast-forward한다",
          command: `git push origin <승인커밋I>:${approveBranch.fullRef}`,
        },
        {
          step: "merge-with-trailers",
          note: "트레일러(Test-Diff-Bundle·Test-Diff-Findings)를 출력해 I 위에서 T를 --no-ff 병합하며 커밋 메시지에 부착한다",
          command: `${prefix}cargo run --locked --quiet --package xtask -- test-diff-bundle message ${bundlePath}`,
        },
        {
          step: "local-test-diff",
          note: "푸시 전에 I 기준으로 로컬 xtask test-diff 사전 검증을 통과시킨다",
          command: `${prefix}cargo run --locked --quiet --package xtask -- test-diff <승인커밋I>`,
        },
      ]
    : [];
  const mergeSteps = [
    {
      step: "sync-protected",
      note: "보호·생성물 일괄 동기화 확인",
      command: "node harness/workflow/sync-protected.mjs --check",
    },
    {
      step: "merge-branch-push",
      note: "캐시 복원 조건을 만족하는 merge/<ID>-<M SHA 앞 12자> 브랜치로 푸시한다 (ADR 0214)",
      command:
        mergeBranchInfo !== null
          ? mergeBranchInfo.pushCommand
          : `node harness/workflow/merge-train.mjs branch-name ${id} <병합커밋M>`,
    },
    {
      step: "wait-required-checks",
      note: `master-protect 필수 체크 4종(${REQUIRED_CHECKS.join(", ")}) 통과를 확인한다`,
      command: `just remote-check ${mergeBranchInfo !== null ? mergeBranchInfo.sha : "<병합커밋M>"}`,
    },
    {
      step: "sync-main-checkout",
      note: "master fast-forward 반영 직후 원격 origin/master를 먼저 fetch한 뒤 주 작업 사본을 맞춘다",
      command:
        "git fetch origin master && node harness/workflow/merge-train.mjs sync-main-checkout --apply",
    },
  ];
  const envWithJobs = localBuildEnv(env);
  return {
    id,
    baseRef: base,
    baseSha,
    targetRef: target,
    targetSha,
    changedFileCount: changedFiles.length,
    changedRustFiles,
    approvalsTomlDeprecated: true,
    bundlePath,
    approveBranch: approveBranch.branch,
    mergeBranch: mergeBranchInfo,
    cargoBuildJobs: envWithJobs.CARGO_BUILD_JOBS ?? null,
    requiredChecks: [...REQUIRED_CHECKS],
    testDiffSteps,
    mergeSteps,
  };
};

const formatBranchText = (info) =>
  [
    `branch: ${info.branch}`,
    `fullRef: ${info.fullRef}`,
    `sha: ${info.sha}`,
    `cacheRestoreEligible: ${info.cacheRestoreEligible ? "yes" : "no"}`,
    `push: ${info.pushCommand}`,
    `requiredChecks: ${info.requiredChecks.join(", ")}`,
  ].join("\n");

const formatSyncMainText = (info) =>
  [
    `mainCheckout: ${info.mainPath}`,
    `branch: ${info.branch ?? "(detached)"}`,
    `clean: ${info.clean ? "yes" : "no"}`,
    `head: ${info.headSha}`,
    `${info.remoteRef}: ${info.remoteSha}`,
    `state: ${info.state} (ahead=${info.ahead}, behind=${info.behind})`,
    `synced: ${info.synced ? "yes" : "no"}`,
    `preflightFetch: ${info.fetchCommand}`,
    ...(info.updated ? ["updated: yes (fast-forwarded)"] : []),
    ...(!info.synced && info.command !== null ? [`next: ${info.command}`] : []),
  ].join("\n");

const formatPreflightText = (plan) =>
  [
    `merge-train preflight: ${plan.id}`,
    `base: ${plan.baseRef} (${plan.baseSha})`,
    `target: ${plan.targetRef} (${plan.targetSha})`,
    `changedFiles: ${plan.changedFileCount} (rust: ${plan.changedRustFiles.length})`,
    `approvals.toml: deprecated (use ${plan.bundlePath} with --mode merge-head)`,
    `requiredChecks: ${plan.requiredChecks.join(", ")}`,
    ...(plan.cargoBuildJobs !== null
      ? [`localBuildEnv: CARGO_BUILD_JOBS=${plan.cargoBuildJobs}`]
      : []),
    ...(plan.testDiffSteps.length > 0
      ? [
          "",
          "[기존 Rust 테스트 변경 시 승인 묶음 절차]",
          ...plan.testDiffSteps.map(
            (item, index) =>
              `${index + 1}. [${item.step}] ${item.note}\n   $ ${item.command}`,
          ),
        ]
      : []),
    "",
    "[통합 병합 열차 절차]",
    ...plan.mergeSteps.map(
      (item, index) =>
        `${index + 1}. [${item.step}] ${item.note}\n   $ ${item.command}`,
    ),
  ].join("\n");

const parseFlags = (argv) => {
  const flags = {};
  const positional = [];
  for (let index = 0; index < argv.length; index += 1) {
    const token = argv[index];
    if (token.startsWith("--")) {
      const eq = token.indexOf("=");
      if (eq >= 0) {
        flags[token.slice(2, eq)] = token.slice(eq + 1);
      } else {
        const key = token.slice(2);
        const next = argv[index + 1];
        if (
          ["apply", "check", "test-diff", "retire", "help"].includes(key) ||
          next === undefined ||
          next.startsWith("--")
        ) {
          flags[key] = true;
        } else {
          flags[key] = next;
          index += 1;
        }
      }
    } else {
      positional.push(token);
    }
  }
  return { flags, positional };
};

const USAGE =
  "사용법:\n" +
  "  node harness/workflow/merge-train.mjs branch-name <ID> [SHA|REF] [--repo <경로>] [--format text|json]\n" +
  "  node harness/workflow/merge-train.mjs release-branch <버전> [SHA|REF] [--repo <경로>] [--format text|json]\n" +
  "  node harness/workflow/merge-train.mjs preflight --id <ID> [--base <REF>] [--target <REF>] [--merge-commit <SHA>] [--test-diff] [--retire] [--repo <경로>] [--format text|json]\n" +
  "  node harness/workflow/merge-train.mjs sync-main-checkout [--check|--apply] [--remote-ref <REF>] [--repo <경로>] [--format text|json]\n";

export const runCli = (
  argv,
  { env = process.env, runGit = defaultRunGit } = {},
) => {
  const { flags, positional } = parseFlags(argv);
  if (flags.help === true || positional.length === 0) {
    return {
      status: flags.help === true ? 0 : 2,
      stdout: flags.help === true ? USAGE : "",
      stderr: flags.help === true ? "" : USAGE,
    };
  }
  const format = flags.format ?? "text";
  if (!["text", "json"].includes(format)) {
    return {
      status: 2,
      stdout: "",
      stderr: `알 수 없는 출력 형식: ${format} (허용: text, json)\n`,
    };
  }
  const root = flags.repo !== undefined ? resolve(flags.repo) : repoRoot;
  const subcommand = positional[0];
  try {
    if (subcommand === "branch-name") {
      const id = positional[1] ?? flags.id;
      const shaOrRef = positional[2] ?? flags.sha ?? "HEAD";
      const info = computeMergeBranch(id, shaOrRef, { root, runGit });
      return {
        status: 0,
        stdout:
          format === "json"
            ? `${JSON.stringify(info, undefined, 2)}\n`
            : `${formatBranchText(info)}\n`,
        stderr: "",
      };
    }
    if (subcommand === "release-branch") {
      const version = positional[1] ?? flags.version;
      const shaOrRef = positional[2] ?? flags.sha ?? "HEAD";
      const info = computeReleaseBranch(version, shaOrRef, { root, runGit });
      return {
        status: 0,
        stdout:
          format === "json"
            ? `${JSON.stringify(info, undefined, 2)}\n`
            : `${formatBranchText(info)}\n`,
        stderr: "",
      };
    }
    if (subcommand === "preflight") {
      const id = flags.id ?? positional[1];
      const plan = buildPreflight({
        id,
        base: flags.base ?? "origin/master",
        target: flags.target ?? "HEAD",
        mergeCommit: flags["merge-commit"],
        testDiff: flags["test-diff"] === true,
        retire: flags.retire === true,
        root,
        env,
        runGit,
      });
      return {
        status: 0,
        stdout:
          format === "json"
            ? `${JSON.stringify(plan, undefined, 2)}\n`
            : `${formatPreflightText(plan)}\n`,
        stderr: "",
      };
    }
    if (subcommand === "sync-main-checkout") {
      const apply = flags.apply === true;
      const info = syncMainCheckout(root, {
        apply,
        remoteRef: flags["remote-ref"] ?? "origin/master",
        runGit,
      });
      return {
        status: info.synced ? 0 : 1,
        stdout:
          format === "json"
            ? `${JSON.stringify(info, undefined, 2)}\n`
            : `${formatSyncMainText(info)}\n`,
        stderr: "",
      };
    }
    return {
      status: 2,
      stdout: "",
      stderr: `알 수 없는 하위 명령: ${subcommand}\n${USAGE}`,
    };
  } catch (error) {
    return {
      status: 1,
      stdout: "",
      stderr: `${error instanceof Error ? error.message : String(error)}\n`,
    };
  }
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const result = runCli(process.argv.slice(2));
  if (result.stdout !== "") process.stdout.write(result.stdout);
  if (result.stderr !== "") process.stderr.write(result.stderr);
  process.exitCode = result.status;
}
