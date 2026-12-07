import { lstatSync, readFileSync, realpathSync } from "node:fs";
import { dirname, isAbsolute, join } from "node:path";
import {
  git,
  hasWorktree,
  loadProject,
} from "../../.claude/hooks/lib/project.mjs";

const COMMON_QUERY = [
  "rev-parse",
  "--path-format=absolute",
  "--git-common-dir",
];
const GITDIR_QUERY = ["rev-parse", "--absolute-git-dir"];
const TOPLEVEL_QUERY = ["rev-parse", "--show-toplevel"];
const SESSION_QUERY = [
  "rev-parse",
  "--absolute-git-dir",
  "--show-toplevel",
  "--path-format=absolute",
  "--git-common-dir",
];

const combinedFacts = (directory) => {
  const lines = git(directory, SESSION_QUERY)?.split("\n");
  if (lines?.length !== 4 || lines[3] !== "") {
    return undefined;
  }
  const [gitdir, root, common] = lines.slice(0, 3).map((line) => line.trim());
  return [gitdir, root, common].every((value) => value !== "")
    ? { gitdir, root, common }
    : undefined;
};

export const sessionProject = (cwd = process.cwd()) => {
  const directory = realpathSync(cwd);
  const combined = combinedFacts(directory);
  const common = combined?.common ?? git(directory, COMMON_QUERY)?.trim();
  const gitdir = combined?.gitdir ?? git(directory, GITDIR_QUERY)?.trim();
  if (!common || !gitdir)
    throw new Error("세션의 git 관리 폴더를 확인하지 못했다");
  const project = loadProject(dirname(realpathSync(common)), common);
  const root = combined?.root ?? git(directory, TOPLEVEL_QUERY)?.trim();
  if (!hasWorktree(project, root)) throw new Error("등록된 작업 사본이 아니다");
  return { project, root, cwd: directory, common, gitdir };
};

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

const readRaw = (path) => {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return undefined;
  }
};

const realOrSelf = (path) => {
  try {
    return realpathSync.native(path);
  } catch {
    return path;
  }
};

const GITFILE = /^gitdir: (\/[^\n]*)\n$/u;

export const sharesGitDirectory = (root, gitdir) => {
  const pointer = join(root, ".git");
  const entry = entryOf(pointer);
  if (entry?.isDirectory() === true) {
    return realOrSelf(pointer) === realOrSelf(gitdir);
  }
  if (entry?.isFile() !== true) {
    return false;
  }
  const target = GITFILE.exec(readRaw(pointer) ?? "")?.[1];
  return (
    target !== undefined &&
    isAbsolute(target) &&
    realOrSelf(target) === realOrSelf(gitdir)
  );
};

const HEAD_BRANCH = /^ref: refs\/heads\/([^\n]+)\n$/u;
const PLAIN_BRANCH = /^[A-Za-z0-9_][A-Za-z0-9._/-]*$/u;
const OBJECT_ID = /^(?:[0-9a-f]{40}|[0-9a-f]{64})\n$/u;

const plainBranch = (name) =>
  PLAIN_BRANCH.test(name) &&
  !/\.\.|\/\/|\/\.|\.lock(?:\/|$)|[./]$/u.test(name) &&
  !/^(?:refs|heads|tags|remotes|worktrees|main-worktree)\//u.test(name) &&
  !/^[A-Z_-]+$/u.test(name);

const packedNames = (common) =>
  (readRaw(join(common, "packed-refs")) ?? "")
    .split("\n")
    .map((line) => line.slice(line.indexOf(" ") + 1));

const looseBranchIsPlain = (common, name) => {
  const path = join(common, "refs", "heads", name);
  const entry = entryOf(path);
  if (entry === undefined) {
    return true;
  }
  return entry.isFile() && OBJECT_ID.test(readRaw(path) ?? "");
};

export const headBranch = ({ gitdir, common }) => {
  const head = join(gitdir, "HEAD");
  if (
    entryOf(head)?.isFile() !== true ||
    entryOf(join(common, "reftable")) !== undefined
  ) {
    return undefined;
  }
  const name = HEAD_BRANCH.exec(readRaw(head) ?? "")?.[1];
  if (name === undefined || !plainBranch(name)) {
    return undefined;
  }
  const rivals = [name, `refs/${name}`, `refs/tags/${name}`];
  const packed = packedNames(common);
  const ambiguous =
    rivals.some(
      (rival) =>
        entryOf(join(gitdir, rival)) !== undefined ||
        entryOf(join(common, rival)) !== undefined,
    ) || rivals.some((rival) => packed.includes(rival));
  return ambiguous || !looseBranchIsPlain(common, name)
    ? undefined
    : { branch: name };
};
