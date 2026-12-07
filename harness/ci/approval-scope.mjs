import { spawnSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const APPROVAL_BRANCH_PREFIX = "refs/heads/merge/approve-";
export const MASTER_REF = "refs/heads/master";
export const APPROVALS_FILE = "harness/test-diff/approvals.toml";
const ZERO_COMMIT = "0".repeat(40);
const BUNDLE_FILE =
  /^harness\/test-diff\/bundles\/[A-Za-z0-9][A-Za-z0-9._-]*\.toml$/u;
const COMMIT = /^[0-9a-f]{40}$/u;
const REGULAR_FILE = "100644";
const KEPT_STATUSES = new Set(["A", "M"]);

export const approvalOnlyPath = (path) =>
  path === APPROVALS_FILE || BUNDLE_FILE.test(path);

const full = (note) => ({ heavy: "yes", note: `전체 검사: ${note}` });

export const parseRawDiff = (text) => {
  const fields = text.split("\0");
  const entries = [];
  for (let index = 0; index + 1 < fields.length; index += 2) {
    const header = /^:(\d{6}) (\d{6}) [0-9a-f]+ [0-9a-f]+ ([A-Z])$/u.exec(
      fields[index],
    );
    if (header === null) return undefined;
    entries.push({
      oldMode: header[1],
      newMode: header[2],
      status: header[3],
      path: fields[index + 1],
    });
  }
  return fields.at(-1) === "" ? entries : undefined;
};

export const scopeFor = (event, repository) => {
  if (event.name !== "push") return full(`${event.name} 이벤트`);
  if (!event.ref.startsWith(APPROVAL_BRANCH_PREFIX))
    return full(`${event.ref}는 승인 기록 브랜치가 아니다`);
  if (!COMMIT.test(event.sha) || repository.head() !== event.sha)
    return full("체크아웃한 커밋이 푸시 커밋과 다르다");
  const parents = repository.parents(event.sha);
  if (!Array.isArray(parents) || parents.length !== 1)
    return full("단일 부모 커밋이 아니다");
  const master = repository.remoteMaster();
  if (master === undefined || parents[0] !== master)
    return full("첫 부모가 origin/master 머리가 아니다");
  const changes = repository.changes(master, event.sha);
  if (!Array.isArray(changes) || changes.length === 0)
    return full("바뀐 파일을 확인하지 못했다");
  const other = changes.filter(
    (change) =>
      !KEPT_STATUSES.has(change.status) ||
      change.newMode !== REGULAR_FILE ||
      !approvalOnlyPath(change.path),
  );
  if (other.length !== 0)
    return full(
      `승인 기록 밖의 변경: ${other.map((change) => `${change.status} ${change.path}`).join(", ")}`,
    );
  return {
    heavy: "no",
    note: `승인 기록 전용 커밋: ${changes.map((change) => change.path).join(", ")}`,
  };
};

export const masterMacosScopeFor = (event, repository) => {
  if (event.name !== "push") return full(`${event.name} 이벤트`);
  if (event.ref !== MASTER_REF)
    return full(`${event.ref}는 master 브랜치가 아니다`);
  if (!COMMIT.test(event.sha) || repository.head() !== event.sha)
    return full("체크아웃한 커밋이 푸시 커밋과 다르다");
  if (!COMMIT.test(event.before) || event.before === ZERO_COMMIT)
    return full("이전 master 커밋을 확인할 수 없다");
  const parents = repository.parents(event.sha);
  if (!Array.isArray(parents) || parents.length !== 1)
    return full("단일 부모 커밋이 아니다");
  if (parents[0] !== event.before)
    return full("이전 master 커밋에서 한 커밋 전진한 푸시가 아니다");
  const changes = repository.changes(event.before, event.sha);
  if (!Array.isArray(changes) || changes.length === 0)
    return full("바뀐 파일을 확인하지 못했다");
  const other = changes.filter(
    (change) =>
      !KEPT_STATUSES.has(change.status) ||
      change.newMode !== REGULAR_FILE ||
      !approvalOnlyPath(change.path),
  );
  if (other.length !== 0)
    return full(
      `승인 기록 밖의 변경: ${other.map((change) => `${change.status} ${change.path}`).join(", ")}`,
    );
  return {
    heavy: "no",
    note: `master 승인 기록 전용 커밋: ${changes.map((change) => change.path).join(", ")}`,
  };
};

const REDIRECTING = [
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
  "GIT_EXTERNAL_DIFF",
  "GIT_GRAFT_FILE",
];

export const gitRepository = (root) => {
  const git = (args) => {
    const result = spawnSync(
      "git",
      [
        "--no-replace-objects",
        "-C",
        root,
        "-c",
        "core.fsmonitor=false",
        ...args,
      ],
      {
        encoding: "utf8",
        env: {
          ...Object.fromEntries(
            Object.entries(process.env).filter(
              ([key]) => !REDIRECTING.includes(key),
            ),
          ),
          GIT_CONFIG_GLOBAL: "/dev/null",
          GIT_CONFIG_NOSYSTEM: "1",
          GIT_GRAFT_FILE: "/dev/null",
        },
        maxBuffer: 16 * 1024 * 1024,
      },
    );
    return result.status === 0 ? result.stdout : undefined;
  };
  const commit = (ref) => {
    const out = git(["rev-parse", "--verify", "--quiet", `${ref}^{commit}`]);
    const sha = out?.trim();
    return sha !== undefined && COMMIT.test(sha) ? sha : undefined;
  };
  return {
    head: () => commit("HEAD"),
    remoteMaster: () => commit("refs/remotes/origin/master"),
    parents: (sha) => {
      const out = git(["rev-list", "--parents", "-n", "1", sha]);
      if (out === undefined) return undefined;
      const [self, ...rest] = out.trim().split(" ");
      return self === sha && rest.every((item) => COMMIT.test(item))
        ? rest
        : undefined;
    },
    changes: (base, sha) => {
      const out = git([
        "diff-tree",
        "-r",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=none",
        base,
        sha,
      ]);
      return out === undefined ? undefined : parseRawDiff(out);
    },
  };
};

if (
  process.argv[1] !== undefined &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const mode = process.argv[2];
  if (
    process.argv.length > 3 ||
    (mode !== undefined && mode !== "--master-macos")
  ) {
    process.stderr.write(
      "사용법: node harness/ci/approval-scope.mjs [--master-macos]\n",
    );
    process.exitCode = 2;
  } else {
    const scope =
      mode === "--master-macos"
        ? masterMacosScopeFor(
            {
              name: process.env.EVENT_NAME ?? "",
              ref: process.env.REF ?? "",
              before: process.env.BEFORE ?? "",
              sha: process.env.SHA ?? "",
            },
            gitRepository(process.cwd()),
          )
        : scopeFor(
            {
              name: process.env.EVENT_NAME ?? "",
              ref: process.env.REF ?? "",
              sha: process.env.SHA ?? "",
            },
            gitRepository(process.cwd()),
          );
    process.stdout.write(`${scope.note}\n`);
    process.stdout.write(`heavy=${scope.heavy}\n`);
    if (scope.heavy === "no" && process.env.GITHUB_OUTPUT !== undefined) {
      appendFileSync(process.env.GITHUB_OUTPUT, `heavy=${scope.heavy}\n`);
    }
  }
}
