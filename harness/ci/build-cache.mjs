import { spawnSync } from "node:child_process";
import {
  existsSync,
  lstatSync,
  readdirSync,
  rmSync,
  utimesSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const OLD_TIME = new Date("2001-01-01T00:00:00Z");

export const KEY_COMMIT = /-([0-9a-f]{40})$/u;

export const PRUNED_NAMES = new Set(["incremental", "tmp", "coverage"]);

export const PRUNED_SUFFIXES = [".profraw", ".profdata"];

export const TRUSTED_REF = "refs/heads/master";

export const CACHE_PATHS = [
  "~/.cargo/registry/index",
  "~/.cargo/registry/cache",
  "~/.cargo/git/db",
  "~/.cargo/bin/cargo-mutants",
  "~/.cargo/.crates.toml",
  "~/.cargo/.crates2.json",
  "target",
  "apps/desktop/src-tauri/gen",
];

export const commitFromKey = (key) => KEY_COMMIT.exec(key ?? "")?.[1];

export const localPath = (root, home, path) =>
  path.startsWith("~/") ? join(home, path.slice(2)) : join(root, path);

export const provenanceProblem = (key, listing) => {
  const entries = Array.isArray(listing?.actions_caches)
    ? listing.actions_caches.filter((entry) => entry?.key === key)
    : undefined;
  if (entries === undefined) return "캐시 목록을 읽지 못했다";
  if (entries.length === 0) return "복원한 키가 캐시 목록에 없다";
  const foreign = entries.filter((entry) => entry.ref !== TRUSTED_REF);
  return foreign.length === 0
    ? undefined
    : `master 밖에서 만든 같은 키의 캐시가 있다(${foreign.map((entry) => entry.ref).join(", ")})`;
};

const cacheListing = (repository, key) => {
  const run = spawnSync(
    "gh",
    [
      "api",
      "--method",
      "GET",
      `repos/${repository}/actions/caches`,
      "-f",
      `key=${key}`,
      "-F",
      "per_page=100",
    ],
    { encoding: "utf8", maxBuffer: 16 * 1024 * 1024 },
  );
  if (run.status !== 0) return undefined;
  try {
    return JSON.parse(run.stdout);
  } catch {
    return undefined;
  }
};

const discard = (root, home) =>
  CACHE_PATHS.forEach((path) =>
    rmSync(localPath(root, home, path), { recursive: true, force: true }),
  );

const git = (root, args) => {
  const run = spawnSync(
    "git",
    ["--no-replace-objects", "-c", "core.quotepath=false", ...args],
    { cwd: root, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 },
  );
  return run.status === 0
    ? { lines: run.stdout.split("\0").filter((line) => line !== "") }
    : { problem: (run.stderr ?? "").trim() || `git ${args[0]} 실패` };
};

export const ancestors = (path) => {
  const found = [];
  let current = dirname(path);
  while (current !== "." && current !== "/" && current !== "") {
    found.push(current);
    current = dirname(current);
  }
  return found;
};

export const agedPaths = (tracked, changed) => {
  const fresh = new Set(changed);
  const freshDirectories = new Set(changed.flatMap(ancestors));
  const files = tracked.filter((path) => !fresh.has(path));
  const directories = [...new Set(tracked.flatMap(ancestors))]
    .filter((directory) => !freshDirectories.has(directory))
    .sort();
  return { files, directories };
};

export const restorePlan = (root, key) => {
  const commit = commitFromKey(key);
  if (commit === undefined)
    return {
      fallback: "맞는 빌드 캐시가 없다. 작업 공간 크레이트를 새로 빌드한다",
    };
  const exists = spawnSync(
    "git",
    ["--no-replace-objects", "cat-file", "-e", `${commit}^{commit}`],
    { cwd: root },
  );
  if (exists.status !== 0)
    return {
      fallback: `캐시를 만든 커밋 ${commit}이 저장소에 없다. 작업 공간 크레이트를 새로 빌드한다`,
    };
  const changed = git(root, [
    "diff",
    "--name-only",
    "--no-renames",
    "-z",
    commit,
    "--",
  ]);
  const untracked = git(root, ["ls-files", "--others", "-z"]);
  const tracked = git(root, ["ls-files", "-z"]);
  const problem = [changed, untracked, tracked].find(
    (result) => result.problem !== undefined,
  );
  if (problem !== undefined)
    return {
      fallback: `바뀐 파일을 확인하지 못했다(${problem.problem}). 작업 공간 크레이트를 새로 빌드한다`,
    };
  return {
    commit,
    changed: [...new Set([...changed.lines, ...untracked.lines])].sort(),
    ...agedPaths(tracked.lines, [...changed.lines, ...untracked.lines]),
  };
};

const age = (root, path) => {
  const full = join(root, path);
  if (!existsSync(full) || lstatSync(full).isSymbolicLink()) return 0;
  utimesSync(full, OLD_TIME, OLD_TIME);
  return 1;
};

export const restore = (root, key, environment, listing = cacheListing) => {
  if (commitFromKey(key) !== undefined) {
    const problem = provenanceProblem(
      key,
      listing(environment.GITHUB_REPOSITORY ?? "", key),
    );
    if (problem !== undefined) {
      discard(root, environment.HOME ?? "");
      process.stdout.write(
        `build-cache: ${problem}. 복원한 캐시를 지우고 새로 빌드한다\n`,
      );
      return 0;
    }
  }
  const plan = restorePlan(root, key);
  if (plan.fallback !== undefined) {
    process.stdout.write(`build-cache: ${plan.fallback}\n`);
    return 0;
  }
  const files = plan.files.reduce((count, path) => count + age(root, path), 0);
  const directories = plan.directories.reduce(
    (count, path) => count + age(root, path),
    0,
  );
  process.stdout.write(
    `build-cache: 캐시 커밋 ${plan.commit}, 바뀐 경로 ${plan.changed.length}개는 새 시각으로 두고 파일 ${files}개와 폴더 ${directories}개를 옛 시각으로 맞췄다\n`,
  );
  return 0;
};

export const prunable = (name, isDirectory) =>
  isDirectory
    ? PRUNED_NAMES.has(name) || name.startsWith("screen-audit-")
    : PRUNED_SUFFIXES.some((suffix) => name.endsWith(suffix));

const pruneUnder = (directory, depth) =>
  readdirSync(directory, { withFileTypes: true }).reduce((count, entry) => {
    const full = join(directory, entry.name);
    if (entry.isSymbolicLink()) return count;
    if (prunable(entry.name, entry.isDirectory())) {
      rmSync(full, { recursive: true, force: true });
      return count + 1;
    }
    return entry.isDirectory() && depth > 0
      ? count + pruneUnder(full, depth - 1)
      : count;
  }, 0);

export const prune = (root) => {
  const target = join(root, "target");
  const removed = existsSync(target) ? pruneUnder(target, 3) : 0;
  process.stdout.write(`build-cache: 저장 전에 ${removed}개를 지웠다\n`);
  return 0;
};

const repoRoot = resolve(fileURLToPath(import.meta.url), "..", "..", "..");

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [mode, ...rest] = process.argv.slice(2);
  process.exitCode =
    mode === "restore" && rest.length === 0
      ? restore(repoRoot, process.env.CACHE_KEY, process.env)
      : mode === "prune" && rest.length === 0
        ? prune(repoRoot)
        : (process.stderr.write(
            "사용법: node harness/ci/build-cache.mjs restore|prune (restore는 CACHE_KEY, GH_TOKEN, GITHUB_REPOSITORY 환경 변수)\n",
          ),
          2);
}
