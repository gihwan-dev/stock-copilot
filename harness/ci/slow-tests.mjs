import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const MANIFEST_FILE = "harness/ci/slow-tests.json";

export const RUNNER_FILE = "harness/ci/slow-tests.mjs";

export const ONLY_SLOW = "--only-slow";

const KINDS = ["node", "nextest"];

const NODE_FIELDS = ["file", "name", "triggers", "reason"];

const NEXTEST_FIELDS = ["binary", "name", "triggers", "reason"];

const RUST_SOURCE = "crates/xtask/src";

export const readManifest = (root) =>
  JSON.parse(readFileSync(join(root, MANIFEST_FILE), "utf8"));

const filledText = (value) => typeof value === "string" && value.trim() !== "";

const exactFields = (entry, fields) =>
  typeof entry === "object" &&
  entry !== null &&
  Object.keys(entry).length === fields.length &&
  fields.every((field) => field in entry);

const rustFiles = (folder) =>
  readdirSync(folder, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory()
      ? rustFiles(join(folder, entry.name))
      : entry.name.endsWith(".rs")
        ? [join(folder, entry.name)]
        : [],
  );

const rustTestExists = (root, name) => {
  const folder = join(root, RUST_SOURCE);
  if (!existsSync(folder)) return false;
  const last = name.split("::").at(-1);
  const pattern = new RegExp(`#\\[test\\]\\s*fn ${last}\\(\\)`, "u");
  return rustFiles(folder).some((file) =>
    pattern.test(readFileSync(file, "utf8")),
  );
};

const nodeTestExists = (root, entry) =>
  existsSync(join(root, entry.file)) &&
  readFileSync(join(root, entry.file), "utf8").includes(
    `test(${JSON.stringify(entry.name)}`,
  );

export const manifestProblems = (manifest, root) => {
  if (
    !exactFields(manifest, ["groups", "node", "nextest"]) ||
    typeof manifest.groups !== "object" ||
    manifest.groups === null ||
    !Array.isArray(manifest.node) ||
    !Array.isArray(manifest.nextest)
  )
    return [`${MANIFEST_FILE}: groups, node, nextest 세 칸만 있어야 한다`];
  const groups = Object.entries(manifest.groups).flatMap(([name, paths]) =>
    Array.isArray(paths) && paths.length > 0 && paths.every(filledText)
      ? []
      : [
          `${MANIFEST_FILE}: 묶음 ${name}은 비어 있지 않은 경로 목록이어야 한다`,
        ],
  );
  const triggerProblems = (label, triggers) =>
    Array.isArray(triggers) && triggers.length > 0 && triggers.every(filledText)
      ? triggers
          .filter(
            (trigger) =>
              trigger.startsWith("@") && !(trigger.slice(1) in manifest.groups),
          )
          .map((trigger) => `${label}: 없는 묶음 ${trigger}`)
      : [`${label}: triggers는 비어 있지 않은 경로 목록이어야 한다`];
  const node = manifest.node.flatMap((entry, index) => {
    const label = `${MANIFEST_FILE} node[${index}]`;
    if (
      !exactFields(entry, NODE_FIELDS) ||
      ![entry.file, entry.name, entry.reason].every(filledText)
    )
      return [`${label}: ${NODE_FIELDS.join(", ")} 칸이 채워져 있어야 한다`];
    return [
      ...triggerProblems(label, entry.triggers),
      ...(nodeTestExists(root, entry)
        ? []
        : [`${label}: ${entry.file}에 테스트 "${entry.name}"가 없다`]),
    ];
  });
  const nextest = manifest.nextest.flatMap((entry, index) => {
    const label = `${MANIFEST_FILE} nextest[${index}]`;
    if (
      !exactFields(entry, NEXTEST_FIELDS) ||
      ![entry.binary, entry.name, entry.reason].every(filledText)
    )
      return [`${label}: ${NEXTEST_FIELDS.join(", ")} 칸이 채워져 있어야 한다`];
    return [
      ...triggerProblems(label, entry.triggers),
      ...(rustTestExists(root, entry.name)
        ? []
        : [`${label}: ${RUST_SOURCE}에 테스트 ${entry.name}가 없다`]),
    ];
  });
  const keys = [
    ...manifest.node.map((entry) => `node ${entry.name}`),
    ...manifest.nextest.map((entry) => `nextest ${entry.name}`),
  ];
  const duplicates = keys
    .filter((key, index) => keys.indexOf(key) !== index)
    .map((key) => `${MANIFEST_FILE}: 두 번 있다: ${key}`);
  return [...groups, ...node, ...nextest, ...duplicates];
};

export const expandTriggers = (manifest, entry) => [
  MANIFEST_FILE,
  RUNNER_FILE,
  ...(entry.file === undefined ? [] : [entry.file]),
  ...entry.triggers.flatMap((trigger) =>
    trigger.startsWith("@") ? manifest.groups[trigger.slice(1)] : [trigger],
  ),
];

export const triggered = (manifest, entry, changed) => {
  const triggers = expandTriggers(manifest, entry);
  return changed.some((path) =>
    triggers.some((trigger) => path.startsWith(trigger)),
  );
};

const gitLines = (root, args) => {
  const run = spawnSync("git", args, {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  return run.status === 0
    ? { lines: run.stdout.split("\0").filter((line) => line !== "") }
    : { problem: run.stderr.trim() };
};

export const changedFiles = (root, base) => {
  const diff = gitLines(root, [
    "diff",
    "--name-only",
    "--no-renames",
    "-z",
    base,
    "--",
  ]);
  if (diff.problem !== undefined) return diff;
  const untracked = gitLines(root, [
    "ls-files",
    "--others",
    "--exclude-standard",
    "-z",
  ]);
  if (untracked.problem !== undefined) return untracked;
  return { lines: [...new Set([...diff.lines, ...untracked.lines])].sort() };
};

export const selection = (manifest, kind, mode) => {
  const entries = manifest[kind];
  if (mode.kind === "only-slow") return { run: entries, deferred: [] };
  if (mode.kind === "everything") return { run: entries, deferred: [] };
  return {
    run: entries.filter((entry) => triggered(manifest, entry, mode.changed)),
    deferred: entries.filter(
      (entry) => !triggered(manifest, entry, mode.changed),
    ),
  };
};

const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\/]/gu, "\\$&");

const exactName = (name) => `/^${escaped(name)}$/`;

const globMatches = (glob, path) =>
  new RegExp(
    `^${glob
      .split("*")
      .map((part) => part.replace(/[.+?^${}()|[\]\\]/gu, "\\$&"))
      .join("[^/]*")}$`,
    "u",
  ).test(path);

export const nodeArguments = (manifest, mode, glob) => {
  const inGlob = (entry) => globMatches(glob, entry.file);
  const { run, deferred } = selection(manifest, "node", mode);
  if (mode.kind === "only-slow") {
    const chosen = run.filter(inGlob);
    return chosen.length === 0
      ? { run: [], deferred: [], args: undefined }
      : {
          run: chosen,
          deferred: [],
          args: [
            "--test",
            ...chosen.map(
              (entry) => `--test-name-pattern=${exactName(entry.name)}`,
            ),
            ...[...new Set(chosen.map((entry) => entry.file))].sort(),
          ],
        };
  }
  const later = deferred.filter(inGlob);
  return {
    run: run.filter(inGlob),
    deferred: later,
    args: [
      "--test",
      ...later.map((entry) => `--test-skip-pattern=${exactName(entry.name)}`),
      glob,
    ],
  };
};

const nextestTest = (entry) =>
  `(binary_id(${entry.binary}) & test(=${entry.name}))`;

export const nextestArguments = (manifest, mode) => {
  const { run, deferred } = selection(manifest, "nextest", mode);
  const base = ["nextest", "run", "--workspace", "--locked"];
  if (mode.kind === "only-slow")
    return {
      run,
      deferred: [],
      args:
        run.length === 0
          ? undefined
          : [...base, "-E", run.map(nextestTest).join(" | ")],
    };
  return {
    run,
    deferred,
    args:
      deferred.length === 0
        ? base
        : [...base, "-E", `not (${deferred.map(nextestTest).join(" | ")})`],
  };
};

export const modeFor = (root, selector) => {
  if (selector === ONLY_SLOW) return { kind: "only-slow" };
  if (selector === "") return { kind: "everything", reason: "base가 없다" };
  const changed = changedFiles(root, selector);
  return changed.problem === undefined
    ? { kind: "gate", changed: changed.lines }
    : { kind: "everything", reason: `git diff 실패: ${changed.problem}` };
};

const report = (mode, planned) => {
  const lines = [];
  if (mode.kind === "everything")
    lines.push(`slow-tests: ${mode.reason}. 느린 테스트를 모두 돈다`);
  if (mode.kind === "only-slow")
    lines.push(`slow-tests: 느린 테스트 ${planned.run.length}개만 돈다`);
  if (mode.kind === "gate") {
    if (planned.run.length > 0)
      lines.push(
        `slow-tests: 바뀐 경로에 걸려 게이트에서 도는 느린 테스트 ${planned.run.length}개`,
        ...planned.run.map((entry) => `  + ${entry.name}`),
      );
    if (planned.deferred.length > 0)
      lines.push(
        `slow-tests: 예약 실행(just slow-tests)으로 미룬 느린 테스트 ${planned.deferred.length}개`,
        ...planned.deferred.map((entry) => `  - ${entry.name}`),
      );
  }
  if (lines.length > 0) process.stderr.write(`${lines.join("\n")}\n`);
};

const run = (command, args, root) =>
  spawnSync(command, args, { cwd: root, stdio: "inherit" }).status ?? 1;

const main = (root, argv) => {
  const [selector, kind, glob] = argv;
  if (
    selector === undefined ||
    !KINDS.includes(kind) ||
    (kind === "node") !== (glob !== undefined) ||
    argv.length > 3
  ) {
    process.stderr.write(
      `사용법: node ${RUNNER_FILE} <기준 커밋|''|${ONLY_SLOW}> node '<글롭>' | node ${RUNNER_FILE} <기준 커밋|''|${ONLY_SLOW}> nextest\n`,
    );
    return 2;
  }
  const manifest = readManifest(root);
  const problems = manifestProblems(manifest, root);
  if (problems.length > 0) {
    process.stderr.write(`${problems.join("\n")}\n`);
    return 1;
  }
  const mode = modeFor(root, selector);
  const planned =
    kind === "node"
      ? nodeArguments(manifest, mode, glob)
      : nextestArguments(manifest, mode);
  report(mode, planned);
  if (planned.args === undefined) return 0;
  return kind === "node"
    ? run(process.execPath, planned.args, root)
    : run("cargo", planned.args, root);
};

if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.cwd(), process.argv.slice(2));
}
