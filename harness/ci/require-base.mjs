import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HEAD = "HEAD";
const COMMIT = /^[0-9a-f]{40}$/u;

const REDIRECTING_VARIABLES = new Set([
  "GIT_DIR",
  "GIT_WORK_TREE",
  "GIT_INDEX_FILE",
  "GIT_OBJECT_DIRECTORY",
  "GIT_ALTERNATE_OBJECT_DIRECTORIES",
  "GIT_COMMON_DIR",
  "GIT_SHALLOW_FILE",
  "GIT_CONFIG_GLOBAL",
  "GIT_CONFIG_SYSTEM",
  "GIT_CONFIG_COUNT",
  "GIT_CONFIG_PARAMETERS",
  "GIT_DIFF_OPTS",
  "GIT_ATTR_SOURCE",
]);

const cleanGitEnv = (environment) => ({
  ...Object.fromEntries(
    Object.entries(environment).filter(
      ([name]) => !REDIRECTING_VARIABLES.has(name),
    ),
  ),
  GIT_CONFIG_GLOBAL: "/dev/null",
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_GRAFT_FILE: "/dev/null",
});

const runGit = (root, args, environment = process.env) =>
  spawnSync(
    "git",
    [
      "-C",
      root,
      "--no-replace-objects",
      "-c",
      "core.fsmonitor=false",
      "-c",
      "advice.graftFileDeprecated=false",
      ...args,
    ],
    {
      encoding: "utf8",
      env: cleanGitEnv(environment),
      stdio: ["ignore", "pipe", "pipe"],
      maxBuffer: 16 * 1024 * 1024,
    },
  );

export const resolveComparisonBase = (
  root,
  base,
  environment = process.env,
) => {
  if (typeof base !== "string" || (base !== HEAD && !COMMIT.test(base))) {
    return {
      problem: `기준 커밋은 HEAD 또는 40자리 커밋 ID여야 한다(브랜치·태그 이름은 받지 않는다): ${base ?? ""}`,
    };
  }
  const parsed = runGit(
    root,
    ["rev-parse", "--verify", "--end-of-options", `${base}^{commit}`],
    environment,
  );
  if (parsed.status !== 0) {
    const detail = (parsed.stderr ?? "").trim();
    return {
      problem: `기준 커밋을 찾지 못했다: ${base} (git rev-parse: ${detail})`,
    };
  }
  const resolved = (parsed.stdout ?? "").trim();
  if (!COMMIT.test(resolved)) {
    return { problem: `기준 커밋을 찾지 못했다: ${base}` };
  }
  const ancestry = runGit(
    root,
    ["merge-base", "--is-ancestor", resolved, HEAD],
    environment,
  );
  if (ancestry.status !== 0) {
    return { problem: `기준 커밋 ${resolved}이 HEAD의 조상이 아니다` };
  }
  return { commit: resolved };
};

const main = (root, argv) => {
  if (argv.length !== 1) {
    process.stderr.write(
      "사용법: node harness/ci/require-base.mjs <HEAD|커밋 ID>\n",
    );
    return 2;
  }
  const result = resolveComparisonBase(root, argv[0]);
  if (result.problem !== undefined) {
    process.stderr.write(`require-base: ${result.problem}\n`);
    return 1;
  }
  return 0;
};

if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.cwd(), process.argv.slice(2));
}
