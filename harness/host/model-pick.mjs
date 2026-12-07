import { spawnSync } from "node:child_process";
import {
  existsSync,
  lstatSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const ROLES = ["coordinator", "implementer", "reviewer", "critic"];

export const AGENTS = ["antigravity", "claude", "codex"];

export const HOSTS = ["orca", "antigravity", "claude", "codex", "terminal"];

export const ROLE_MARKER_FILE = "stock-copilot-role";

export const IMPLEMENTER_ROLE_VALUE = "implementer";

export const DEFAULT_LOCAL_CARGO_BUILD_JOBS = "4";

export const MODEL_MATRIX = {
  antigravity: {
    coordinator: {
      model: "gemini-4-carbon-high",
      canonicalModel: "gemini-4-carbon-high",
      effort: "high",
      cliArgs: ["--model", "gemini-4-carbon-high", "--effort", "high"],
    },
    implementer: {
      model: "gemini-4-neon-high",
      canonicalModel: "gemini-4-neon-high",
      effort: "high",
      cliArgs: ["--model", "gemini-4-neon-high", "--effort", "high"],
    },
    reviewer: {
      model: "gemini-4-neon-high",
      canonicalModel: "gemini-4-neon-high",
      effort: "high",
      cliArgs: ["--model", "gemini-4-neon-high", "--effort", "high"],
    },
    critic: {
      model: "gemini-4-neon-high",
      canonicalModel: "gemini-4-neon-high",
      effort: "high",
      cliArgs: ["--model", "gemini-4-neon-high", "--effort", "high"],
    },
  },
  claude: {
    coordinator: {
      model: "fable",
      canonicalModel: "claude-fable-5-2",
      effort: "high",
      cliArgs: ["--model", "fable", "--effort", "high"],
    },
    implementer: {
      model: "opus",
      canonicalModel: "opus",
      effort: "high",
      cliArgs: ["--model", "opus", "--effort", "high"],
    },
    reviewer: {
      model: "opus",
      canonicalModel: "opus",
      effort: "high",
      cliArgs: ["--model", "opus", "--effort", "high"],
    },
    critic: {
      model: "opus",
      canonicalModel: "opus",
      effort: "high",
      cliArgs: ["--model", "opus", "--effort", "high"],
    },
  },
  codex: {
    coordinator: {
      model: "gpt-6.2-sol",
      canonicalModel: "gpt-6.2-sol",
      effort: "high",
      cliArgs: ["--model", "gpt-6.2-sol", "--effort", "high"],
    },
    implementer: {
      model: "gpt-6.2-astra",
      canonicalModel: "gpt-6.2-astra",
      effort: "high",
      cliArgs: ["--model", "gpt-6.2-astra", "--effort", "high"],
    },
    reviewer: {
      model: "gpt-6.2-astra",
      canonicalModel: "gpt-6.2-astra",
      effort: "high",
      cliArgs: ["--model", "gpt-6.2-astra", "--effort", "high"],
    },
    critic: {
      model: "gpt-6.2-astra",
      canonicalModel: "gpt-6.2-astra",
      effort: "high",
      cliArgs: ["--model", "gpt-6.2-astra", "--effort", "high"],
    },
  },
};

const hasEnvPrefix = (env, prefixes) =>
  Object.entries(env).some(
    ([key, value]) =>
      typeof value === "string" &&
      value.trim() !== "" &&
      prefixes.some((prefix) => key.startsWith(prefix)),
  );

const hasEnvKey = (env, keys) =>
  keys.some((key) => typeof env[key] === "string" && env[key].trim() !== "");

export const defaultProbeCli = (command) => {
  const result = spawnSync("which", [command], { encoding: "utf8" });
  return result.status === 0 && result.stdout.trim() !== "";
};

export const detectHost = (env = process.env) => {
  if (hasEnvPrefix(env, ["ORCA_"])) {
    return { host: "orca", source: "env:ORCA_*" };
  }
  if (hasEnvPrefix(env, ["ANTIGRAVITY_", "AGY_"])) {
    return { host: "antigravity", source: "env:ANTIGRAVITY_*" };
  }
  if (hasEnvPrefix(env, ["CLAUDE_"]) || hasEnvKey(env, ["CLAUDECODE"])) {
    return { host: "claude", source: "env:CLAUDE_*" };
  }
  if (hasEnvPrefix(env, ["CODEX_"])) {
    return { host: "codex", source: "env:CODEX_*" };
  }
  return { host: "terminal", source: "default" };
};

export const detectAgent = (env = process.env, probeCli = defaultProbeCli) => {
  if (hasEnvPrefix(env, ["ANTIGRAVITY_", "AGY_"])) {
    return { agent: "antigravity", source: "env:ANTIGRAVITY_*" };
  }
  if (hasEnvPrefix(env, ["CLAUDE_"]) || hasEnvKey(env, ["CLAUDECODE"])) {
    return { agent: "claude", source: "env:CLAUDE_*" };
  }
  if (hasEnvPrefix(env, ["CODEX_"])) {
    return { agent: "codex", source: "env:CODEX_*" };
  }
  const cliCandidates = [
    ["agy", "antigravity"],
    ["antigravity", "antigravity"],
    ["claude", "claude"],
    ["codex", "codex"],
  ];
  for (const [binary, agent] of cliCandidates) {
    if (probeCli(binary)) {
      return { agent, source: `cli:${binary}` };
    }
  }
  return { agent: "claude", source: "fallback" };
};

export const pickModel = ({
  role = "implementer",
  agent,
  host,
  env = process.env,
  probeCli = defaultProbeCli,
} = {}) => {
  if (!ROLES.includes(role)) {
    throw new Error(`알 수 없는 역할: ${role} (허용: ${ROLES.join(", ")})`);
  }
  if (host !== undefined && !HOSTS.includes(host)) {
    throw new Error(`알 수 없는 호스트: ${host} (허용: ${HOSTS.join(", ")})`);
  }
  if (agent !== undefined && !AGENTS.includes(agent)) {
    throw new Error(
      `알 수 없는 에이전트 계열: ${agent} (허용: ${AGENTS.join(", ")})`,
    );
  }
  const detectedHost =
    host !== undefined ? { host, source: "explicit" } : detectHost(env);
  const resolvedAgent =
    agent !== undefined
      ? { agent, source: "explicit" }
      : AGENTS.includes(detectedHost.host)
        ? { agent: detectedHost.host, source: `host:${detectedHost.host}` }
        : detectAgent(env, probeCli);
  const spec = MODEL_MATRIX[resolvedAgent.agent][role];
  const isCi = env.CI === "true" || env.GITHUB_ACTIONS === "true";
  return {
    role,
    host: detectedHost.host,
    hostSource: detectedHost.source,
    agent: resolvedAgent.agent,
    agentSource: resolvedAgent.source,
    model: spec.model,
    canonicalModel: spec.canonicalModel,
    effort: spec.effort,
    cliArgs: [...spec.cliArgs],
    cargoBuildJobs: isCi
      ? (env.CARGO_BUILD_JOBS ?? null)
      : (env.CARGO_BUILD_JOBS ?? DEFAULT_LOCAL_CARGO_BUILD_JOBS),
  };
};

const cleanGitEnv = (env = process.env) => {
  const scrubbed = { ...env };
  for (const key of [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
  ]) {
    delete scrubbed[key];
  }
  return scrubbed;
};

const defaultRunGit = (cwd, args) =>
  spawnSync("git", ["--no-replace-objects", "-C", cwd, ...args], {
    encoding: "utf8",
    env: cleanGitEnv(),
  });

const isNonImplementerBranch = (branch) =>
  branch === undefined ||
  branch === "" ||
  ["master", "main"].includes(branch.toLowerCase()) ||
  /^(?:merge|review|critic|t3)\//iu.test(branch);

const isDelegatedWorktreePath = (root) =>
  /^t3-[0-9a-f]{8}-/iu.test(basename(root));

const parseWorktreePaths = (porcelain) =>
  porcelain
    .split("\n")
    .filter((line) => line.startsWith("worktree "))
    .map((line) => line.slice("worktree ".length).trim())
    .filter((entry) => entry !== "");

const safeRealpath = (target) => {
  try {
    return realpathSync(target);
  } catch {
    return undefined;
  }
};

const verifyGitDirBacklink = (gitDir, worktree) => {
  const backlinkPath = join(gitDir, "gitdir");
  try {
    const stat = lstatSync(backlinkPath);
    if (!stat.isFile() || stat.isSymbolicLink()) {
      return false;
    }
    const raw = readFileSync(backlinkPath, "utf8").trim();
    if (raw === "") {
      return false;
    }
    const resolvedDotGit = resolve(gitDir, raw);
    return safeRealpath(dirname(resolvedDotGit)) === worktree;
  } catch {
    return false;
  }
};

export const inspectWorktree = (worktreePath, runGit = defaultRunGit) => {
  if (typeof worktreePath !== "string" || worktreePath.trim() === "") {
    throw new Error("작업 사본 경로가 필요하다");
  }
  const target = resolve(worktreePath);
  if (!existsSync(target) || !lstatSync(target).isDirectory()) {
    throw new Error(`존재하는 작업 사본 폴더가 아니다: ${target}`);
  }
  const toplevelRun = runGit(target, ["rev-parse", "--show-toplevel"]);
  const gitDirRun = runGit(target, ["rev-parse", "--absolute-git-dir"]);
  const commonDirRun = runGit(target, [
    "rev-parse",
    "--path-format=absolute",
    "--git-common-dir",
  ]);
  if (
    toplevelRun.status !== 0 ||
    gitDirRun.status !== 0 ||
    commonDirRun.status !== 0
  ) {
    throw new Error(`Git 작업 사본을 확인하지 못했다: ${target}`);
  }
  const worktree = realpathSync(toplevelRun.stdout.trim());
  const gitDir = realpathSync(gitDirRun.stdout.trim());
  const commonDir = realpathSync(commonDirRun.stdout.trim());
  const branchRun = runGit(worktree, [
    "symbolic-ref",
    "--quiet",
    "--short",
    "HEAD",
  ]);
  const branch =
    branchRun.status === 0 && branchRun.stdout.trim() !== ""
      ? branchRun.stdout.trim()
      : undefined;
  const isMainWorktree = gitDir === commonDir;
  const worktreesRoot = safeRealpath(join(commonDir, "worktrees"));
  const isUnderCommonWorktrees =
    !isMainWorktree &&
    worktreesRoot !== undefined &&
    dirname(gitDir) === worktreesRoot;
  const listRun = runGit(commonDir, ["worktree", "list", "--porcelain"]);
  const listedPaths =
    listRun.status === 0
      ? parseWorktreePaths(listRun.stdout)
          .slice(1)
          .map(safeRealpath)
          .filter((entry) => entry !== undefined)
      : [];
  const isRegisteredLinkedWorktree =
    listRun.status === 0 && listedPaths.includes(worktree);
  const gitDirBacklinkMatches =
    isUnderCommonWorktrees && verifyGitDirBacklink(gitDir, worktree);
  const markerPath = join(gitDir, ROLE_MARKER_FILE);
  let markerKind;
  let role = null;
  try {
    const stat = lstatSync(markerPath);
    if (stat.isSymbolicLink()) {
      markerKind = "symlink";
    } else if (stat.isDirectory()) {
      markerKind = "directory";
    } else {
      markerKind = "file";
      role = readFileSync(markerPath, "utf8");
    }
  } catch {
    markerKind = "absent";
  }
  return {
    worktree,
    gitDir,
    commonDir,
    branch: branch ?? null,
    isMainWorktree,
    isUnderCommonWorktrees,
    isRegisteredLinkedWorktree,
    gitDirBacklinkMatches,
    markerPath,
    markerKind,
    role,
  };
};

export const validateLinkedWorktreeBoundary = (info) => {
  if (info.isMainWorktree) {
    return "주 작업 사본에는 implementer 역할을 표시하거나 제거할 수 없다";
  }
  if (!info.isUnderCommonWorktrees) {
    return `등록된 연결 작업 사본 gitdir(${join(info.commonDir, "worktrees")}/<이름>) 밖 경로는 허용하지 않는다: ${info.gitDir}`;
  }
  if (!info.isRegisteredLinkedWorktree || !info.gitDirBacklinkMatches) {
    return `git worktree list에 등록된 연결 작업 사본과 일치하지 않는다: ${info.worktree}`;
  }
  return undefined;
};

export const validateImplementerTarget = (info) => {
  if (info.isMainWorktree) {
    return "주 작업 사본에는 implementer 역할을 표시할 수 없다";
  }
  const boundaryProblem = validateLinkedWorktreeBoundary(info);
  if (boundaryProblem !== undefined) {
    return boundaryProblem;
  }
  if (info.branch === null) {
    return "detached HEAD 작업 사본에는 implementer 역할을 표시할 수 없다";
  }
  if (isNonImplementerBranch(info.branch)) {
    return `브랜치 ${info.branch}에는 implementer 역할을 표시할 수 없다 (master·main·merge/*·review/*·critic/*·t3/* 금지)`;
  }
  if (isDelegatedWorktreePath(info.worktree)) {
    return `위임 작업 사본(${basename(info.worktree)})에는 implementer 역할을 표시할 수 없다`;
  }
  if (info.markerKind === "directory" || info.markerKind === "symlink") {
    return `역할 표시 경로가 일반 파일이 아니다(${info.markerKind}): ${info.markerPath}`;
  }
  return undefined;
};

export const markImplementer = (worktreePath, runGit = defaultRunGit) => {
  const info = inspectWorktree(worktreePath, runGit);
  const problem = validateImplementerTarget(info);
  if (problem !== undefined) {
    throw new Error(problem);
  }
  writeFileSync(info.markerPath, IMPLEMENTER_ROLE_VALUE, "utf8");
  return {
    action: "mark-implementer",
    worktree: info.worktree,
    gitDir: info.gitDir,
    branch: info.branch,
    markerPath: info.markerPath,
    role: IMPLEMENTER_ROLE_VALUE,
  };
};

export const clearRole = (worktreePath, runGit = defaultRunGit) => {
  const info = inspectWorktree(worktreePath, runGit);
  const boundaryProblem = validateLinkedWorktreeBoundary(info);
  if (boundaryProblem !== undefined) {
    throw new Error(boundaryProblem);
  }
  if (info.markerKind === "directory") {
    throw new Error(
      `역할 표시 경로가 폴더여서 지울 수 없다: ${info.markerPath}`,
    );
  }
  const removed = info.markerKind !== "absent";
  if (removed) {
    rmSync(info.markerPath, { force: true });
  }
  return {
    action: "clear-role",
    worktree: info.worktree,
    gitDir: info.gitDir,
    branch: info.branch,
    markerPath: info.markerPath,
    removed,
    role: null,
  };
};

export const showRole = (worktreePath, runGit = defaultRunGit) => {
  const info = inspectWorktree(worktreePath, runGit);
  return {
    action: "show-role",
    worktree: info.worktree,
    gitDir: info.gitDir,
    branch: info.branch,
    isMainWorktree: info.isMainWorktree,
    markerPath: info.markerPath,
    markerKind: info.markerKind,
    role: info.role,
  };
};

const formatPickText = (picked) =>
  [
    `role: ${picked.role}`,
    `host: ${picked.host} (${picked.hostSource})`,
    `agent: ${picked.agent} (${picked.agentSource})`,
    `model: ${picked.model} (${picked.canonicalModel})`,
    `effort: ${picked.effort}`,
    `cliArgs: ${picked.cliArgs.join(" ")}`,
    ...(picked.cargoBuildJobs !== null
      ? [`cargoBuildJobs: ${picked.cargoBuildJobs}`]
      : []),
  ].join("\n");

const formatMatrixText = () =>
  AGENTS.flatMap((agent) =>
    ROLES.map((role) => {
      const spec = MODEL_MATRIX[agent][role];
      return `${agent}\t${role}\t${spec.model}\t${spec.canonicalModel}\t${spec.cliArgs.join(" ")}`;
    }),
  ).join("\n");

const formatRoleText = (result) =>
  [
    `action: ${result.action}`,
    `worktree: ${result.worktree}`,
    `branch: ${result.branch ?? "(detached)"}`,
    `marker: ${result.markerPath}`,
    `role: ${result.role ?? "(none)"}`,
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
        if (next === undefined || next.startsWith("--")) {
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
  "  node harness/host/model-pick.mjs [pick] [--role coordinator|implementer|reviewer|critic] [--agent antigravity|claude|codex] [--host orca|antigravity|claude|codex|terminal] [--format json|text]\n" +
  "  node harness/host/model-pick.mjs matrix [--format json|text]\n" +
  "  node harness/host/model-pick.mjs [role-mark] mark-implementer|clear-role|show-role <worktree> [--format json|text]\n";

export const runCli = (
  argv,
  {
    env = process.env,
    probeCli = defaultProbeCli,
    runGit = defaultRunGit,
  } = {},
) => {
  const { flags, positional } = parseFlags(argv);
  if (flags.help === true) {
    return { status: 0, stdout: USAGE, stderr: "" };
  }
  const format = flags.format ?? "text";
  if (!["json", "text"].includes(format)) {
    return {
      status: 2,
      stdout: "",
      stderr: `알 수 없는 출력 형식: ${format} (허용: json, text)\n`,
    };
  }
  const normalized =
    positional[0] === "role-mark" ? positional.slice(1) : positional;
  const subcommand = normalized[0];
  try {
    if (subcommand === "matrix") {
      const stdout =
        format === "json"
          ? `${JSON.stringify(MODEL_MATRIX, undefined, 2)}\n`
          : `${formatMatrixText()}\n`;
      return { status: 0, stdout, stderr: "" };
    }
    if (
      subcommand === "mark-implementer" ||
      subcommand === "clear-role" ||
      subcommand === "show-role"
    ) {
      const target = normalized[1] ?? flags.worktree;
      const result =
        subcommand === "mark-implementer"
          ? markImplementer(target, runGit)
          : subcommand === "clear-role"
            ? clearRole(target, runGit)
            : showRole(target, runGit);
      const stdout =
        format === "json"
          ? `${JSON.stringify(result, undefined, 2)}\n`
          : `${formatRoleText(result)}\n`;
      return { status: 0, stdout, stderr: "" };
    }
    const roleArg =
      subcommand === "pick"
        ? (flags.role ?? normalized[1] ?? "implementer")
        : ROLES.includes(subcommand)
          ? subcommand
          : subcommand === undefined
            ? (flags.role ?? "implementer")
            : undefined;
    if (roleArg === undefined) {
      return {
        status: 2,
        stdout: "",
        stderr: `알 수 없는 하위 명령: ${subcommand}\n${USAGE}`,
      };
    }
    const picked = pickModel({
      role: roleArg,
      agent: flags.agent,
      host: flags.host,
      env,
      probeCli,
    });
    const stdout =
      format === "json"
        ? `${JSON.stringify(picked, undefined, 2)}\n`
        : `${formatPickText(picked)}\n`;
    return { status: 0, stdout, stderr: "" };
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
