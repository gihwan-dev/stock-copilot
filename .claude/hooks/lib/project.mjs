import { execFileSync } from "node:child_process";
import {
  accessSync,
  constants,
  lstatSync,
  readFileSync,
  realpathSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseAllowlist } from "./allowlist.mjs";
import { timedChild } from "./timing.mjs";

const realOrSelf = (path) => {
  try {
    return realpathSync.native(path);
  } catch {
    return path;
  }
};

export const HOOKS_PROJECT_ROOT = realOrSelf(
  resolve(dirname(fileURLToPath(import.meta.url)), "..", "..", ".."),
);

export const ALLOWLIST_FILE = "harness/agent-writable.txt";
export const LOCK_FILE = "harness/claude-hooks/lock.txt";
export const RULES_FILE = "harness/claude-hooks/rules.json";

export const LOCK = Object.freeze({ on: "on", off: "off" });

const GIT_REDIRECTS = [
  "GIT_DIR",
  "GIT_WORK_TREE",
  "GIT_INDEX_FILE",
  "GIT_COMMON_DIR",
  "GIT_OBJECT_DIRECTORY",
  "GIT_CONFIG_PARAMETERS",
  "GIT_CONFIG_COUNT",
];

export const gitEnvironment = () =>
  Object.fromEntries(
    Object.entries(process.env).filter(
      ([name]) => !name.startsWith("GIT_") && !GIT_REDIRECTS.includes(name),
    ),
  );

export const git = (cwd, args) =>
  timedChild(`git ${args[0]}`, () => {
    try {
      return execFileSync("git", ["-C", cwd, ...args], {
        encoding: "utf8",
        env: gitEnvironment(),
        stdio: ["ignore", "pipe", "ignore"],
      });
    } catch {
      return undefined;
    }
  });

const readText = (root, relative) => {
  try {
    return { text: readFileSync(join(root, relative), "utf8") };
  } catch (error) {
    return { problem: `${relative}: ${error.message}` };
  }
};

export const readLock = (root) =>
  readText(root, LOCK_FILE).text === `${LOCK.off}\n` ? LOCK.off : LOCK.on;

export const readAllowlist = (root) => {
  const read = readText(root, ALLOWLIST_FILE);
  if (read.problem !== undefined) {
    return { problem: read.problem };
  }
  const parsed = parseAllowlist(read.text);
  return parsed.problem === undefined
    ? parsed
    : { problem: `${ALLOWLIST_FILE}: ${parsed.problem}` };
};

export const readRules = (root) =>
  JSON.parse(readFileSync(join(root, RULES_FILE), "utf8"));

const isLink = (path) => {
  try {
    return lstatSync(path).isSymbolicLink();
  } catch {
    return true;
  }
};

const readRaw = (path) => {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return undefined;
  }
};

const readTrimmed = (path) => readRaw(path)?.trim();

const GITDIR_PREFIX = "gitdir: ";

const administrativeOf = (path) => {
  const pointer = readTrimmed(join(path, ".git"));
  return pointer === undefined || !pointer.startsWith(GITDIR_PREFIX)
    ? undefined
    : realOrSelf(pointer.slice(GITDIR_PREFIX.length));
};

const linkedWorktreeIsGenuine = (path, common) => {
  if (isLink(path) || realOrSelf(path) !== path) {
    return false;
  }
  const administrative = administrativeOf(path);
  if (
    administrative === undefined ||
    dirname(administrative) !== join(common, "worktrees")
  ) {
    return false;
  }
  const back = readTrimmed(join(administrative, "gitdir"));
  return back !== undefined && realOrSelf(back) === join(path, ".git");
};

const commonDirectoryOf = (root) => {
  const commonText = git(root, [
    "rev-parse",
    "--path-format=absolute",
    "--git-common-dir",
  ]);
  return commonText === undefined ? undefined : realOrSelf(commonText.trim());
};

const listedWorktrees = (root, common) => {
  if (common === undefined) {
    return [root];
  }
  const listed = (git(root, ["worktree", "list", "--porcelain", "-z"]) ?? "")
    .split("\0")
    .filter((field) => field.startsWith("worktree "))
    .map((field) => field.slice("worktree ".length));
  const main = dirname(common);
  const genuine = listed.filter((path) =>
    path === main
      ? !isLink(path) && realOrSelf(path) === path
      : linkedWorktreeIsGenuine(path, common),
  );
  return [...new Set([root, ...genuine])];
};

export const worktreesOf = (root) =>
  listedWorktrees(root, commonDirectoryOf(root));

const UNREADABLE = Object.freeze({
  uid: -1,
  isDirectory: () => false,
  isFile: () => false,
});

const entryOf = (path) => {
  try {
    return lstatSync(path);
  } catch (error) {
    return ["ENOENT", "ENOTDIR"].includes(error?.code) ? undefined : UNREADABLE;
  }
};

const searchable = (path) => {
  try {
    accessSync(path, constants.X_OK);
    return true;
  } catch {
    return false;
  }
};

const GIT_HEAD = /^(?:ref:[ \t\n\r]*refs\/|[0-9a-f]{40})/u;

const ownedBy = (path, user) => entryOf(path)?.uid === user;

export const settledMainCommon = (root, sessionCommon) => {
  if (typeof sessionCommon !== "string") {
    return undefined;
  }
  const administrative = join(root, ".git");
  const head = join(administrative, "HEAD");
  const user = process.geteuid?.();
  const settled =
    user !== undefined &&
    user !== 0 &&
    entryOf(administrative)?.isDirectory() === true &&
    realOrSelf(sessionCommon) === realOrSelf(administrative) &&
    entryOf(join(administrative, "commondir")) === undefined &&
    entryOf(join(administrative, "config.worktree")) === undefined &&
    entryOf(head)?.isFile() === true &&
    GIT_HEAD.test(readRaw(head) ?? "") &&
    searchable(join(administrative, "objects")) &&
    searchable(join(administrative, "refs")) &&
    ownedBy(root, user) &&
    ownedBy(administrative, user) &&
    !/include/iu.test(readRaw(join(administrative, "config")) ?? "include");
  return settled ? realOrSelf(administrative) : undefined;
};

const once = (compute) => {
  const cell = [];
  return () => {
    if (cell.length === 0) {
      cell.push(compute());
    }
    return cell[0];
  };
};

const MEMBERSHIP = Object.freeze({
  member: "member",
  outsider: "outsider",
  unsure: "unsure",
});

const GIT_TRAILING_SPACE = /[ \t\n\r]+$/u;

const listedByOwnAdministrative = (path, common) => {
  if (!linkedWorktreeIsGenuine(path, common)) {
    return MEMBERSHIP.outsider;
  }
  const recorded = readRaw(join(administrativeOf(path), "gitdir"));
  return recorded !== undefined &&
    recorded.replace(GIT_TRAILING_SPACE, "") === join(path, ".git")
    ? MEMBERSHIP.member
    : MEMBERSHIP.unsure;
};

const membershipOf = (path, root, common) => {
  if (path === root) {
    return MEMBERSHIP.member;
  }
  if (common === undefined) {
    return MEMBERSHIP.outsider;
  }
  if (path === dirname(common)) {
    if (!common.endsWith("/.git")) {
      return MEMBERSHIP.unsure;
    }
    return !isLink(path) && realOrSelf(path) === path
      ? MEMBERSHIP.member
      : MEMBERSHIP.outsider;
  }
  return listedByOwnAdministrative(path, common);
};

export const worktreeIndex = (root, sessionCommon = undefined) => {
  const common = once(
    () => settledMainCommon(root, sessionCommon) ?? commonDirectoryOf(root),
  );
  const all = once(() => listedWorktrees(root, common()));
  const verdicts = new Map();
  const has = (path) => {
    if (typeof path !== "string") {
      return false;
    }
    if (!verdicts.has(path)) {
      const membership = membershipOf(path, root, common());
      verdicts.set(
        path,
        membership === MEMBERSHIP.unsure
          ? all().includes(path)
          : membership === MEMBERSHIP.member,
      );
    }
    return verdicts.get(path);
  };
  const rootOf = (path) => {
    for (
      let candidate = dirname(path);
      candidate !== dirname(candidate);
      candidate = dirname(candidate)
    ) {
      if (has(candidate)) {
        return candidate;
      }
    }
    return undefined;
  };
  const owning = (path) => (has(path) ? path : rootOf(path));
  return Object.freeze({ all, has, rootOf, owning });
};

const longestOwner = (worktrees, path) =>
  worktrees
    .filter((root) => path === root || path.startsWith(`${root}/`))
    .sort((left, right) => right.length - left.length)
    .at(0);

export const worktreesFor = (project) =>
  project.worktreeIndex ?? project.worktrees;

export const hasWorktree = (project, path) =>
  project.worktreeIndex === undefined
    ? project.worktrees.includes(path)
    : project.worktreeIndex.has(path);

export const owningWorktree = (project, path) =>
  project.worktreeIndex === undefined
    ? longestOwner(project.worktrees, path)
    : project.worktreeIndex.owning(path);

export const withProject = (project, extra) =>
  Object.defineProperties(
    {},
    {
      ...Object.getOwnPropertyDescriptors(project),
      ...Object.getOwnPropertyDescriptors(extra),
    },
  );

export const trackedAdrs = (root, rules) =>
  (
    git(root, [
      "ls-tree",
      "--name-only",
      rules.paths.adr.reference,
      `${rules.paths.adr.directory}/`,
    ]) ?? ""
  )
    .split("\n")
    .filter((line) => line !== "");

export const lazyProject = (fields, sessionCommon = undefined) => {
  const index = worktreeIndex(fields.root, sessionCommon);
  const adrs = once(() => trackedAdrs(fields.root, fields.rules));
  return Object.defineProperties(
    { ...fields, worktreeIndex: index },
    {
      worktrees: { enumerable: true, get: index.all },
      adrs: { enumerable: true, get: adrs },
    },
  );
};

export const loadProject = (
  root = HOOKS_PROJECT_ROOT,
  sessionCommon = undefined,
) => {
  const rules = readRules(root);
  return lazyProject(
    {
      root,
      lock: readLock(root),
      allowlist: readAllowlist(root),
      rules,
    },
    sessionCommon,
  );
};
