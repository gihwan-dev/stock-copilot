import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, normalize, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import {
  macosCargoConfigArgs,
  macosOnlyFilter,
  macosUnifiedPackages,
  nextestFilter,
  readExclusions,
} from "./linux/exclusions.mjs";
import {
  normalizeCargoLock,
  readWorkspaceMemberNames,
} from "./build-cache.mjs";
import { concurrencyFlags } from "./node-test.mjs";

export const MANIFEST_FILE = "harness/ci/slow-tests.json";

export const RUNNER_FILE = "harness/ci/slow-tests.mjs";

export const ONLY_SLOW = "--only-slow";

export const MACOS_ONLY = "--macos-only";

export const MACOS_RUST_APP = "--macos-rust-app";

export const PLATFORM_NEUTRAL = "--platform-neutral";

export const SCREEN_AUDIT = "--screen-audit";

export const MACOS_HOOKS = "--macos-hooks";

export const LINUX_HOOKS = "--linux-hooks";

export const LINUX_XTASK = "--linux-xtask";

export const LINUX_TEST = "--linux-test";

export const LINUX_TEST_OPTIMIZED_PACKAGES = ["domain", "rust_decimal", "time"];

export const linuxTestCargoConfigArgs = (
  packages = LINUX_TEST_OPTIMIZED_PACKAGES,
) =>
  packages.flatMap((name) => [
    "--config",
    `profile.dev.package.${name}.opt-level=1`,
    "--config",
    `profile.dev.package.${name}.debug-assertions=true`,
    "--config",
    `profile.dev.package.${name}.overflow-checks=true`,
  ]);

export const MACOS_APP_TESTS_FILE = "harness/ci/macos-app-tests.json";

export const MACOS_RUST_APP_TESTS_FILE = "harness/ci/macos-rust-app-tests.json";

export const SCREEN_AUDIT_TESTS_FILE = "harness/ci/screen-audit-tests.json";

export const APP_LINUX_WEIGHTS_FILE = "harness/ci/app-linux-weights.json";

export const MACOS_HOOK_TESTS_FILE = "harness/ci/macos-hook-tests.json";

export const readMacosAppTests = (root) =>
  JSON.parse(readFileSync(join(root, MACOS_APP_TESTS_FILE), "utf8")).files;

export const readMacosRustAppTests = (root) =>
  JSON.parse(readFileSync(join(root, MACOS_RUST_APP_TESTS_FILE), "utf8")).files;

export const readScreenAuditTests = (root) =>
  JSON.parse(readFileSync(join(root, SCREEN_AUDIT_TESTS_FILE), "utf8")).files;

export const readScreenAuditWeights = (root) =>
  JSON.parse(readFileSync(join(root, SCREEN_AUDIT_TESTS_FILE), "utf8")).weights;

export const readAppLinuxWeights = (root) =>
  JSON.parse(readFileSync(join(root, APP_LINUX_WEIGHTS_FILE), "utf8")).weights;

export const DEFAULT_SHARD_WEIGHT = 10;

export const shardFiles = (files, shard, weights = {}) => {
  const [indexText, totalText] = shard.split("/");
  const index = Number(indexText);
  const total = Number(totalText);
  const weightMap =
    typeof weights === "object" && weights !== null && !Array.isArray(weights)
      ? weights
      : {};
  const weightOf = (file) => {
    const value = Object.hasOwn(weightMap, file) ? weightMap[file] : undefined;
    return Number.isInteger(value) && value > 0 ? value : DEFAULT_SHARD_WEIGHT;
  };
  const buckets = Array.from({ length: total }, () => ({ load: 0, files: [] }));
  const ordered = [...files].sort(
    (left, right) =>
      weightOf(right) - weightOf(left) ||
      (left < right ? -1 : left > right ? 1 : 0),
  );
  for (const file of ordered) {
    let target = buckets[0];
    for (const bucket of buckets) {
      if (bucket.load < target.load) target = bucket;
    }
    target.files.push(file);
    target.load += weightOf(file);
  }
  return buckets[index - 1].files.sort();
};

export const readMacosHookTests = (root) =>
  JSON.parse(readFileSync(join(root, MACOS_HOOK_TESTS_FILE), "utf8")).files;

const SHARD = /^--shard=([1-9][0-9]*)\/([1-9][0-9]*)$/u;

export const parseShard = (flag) => {
  const found = SHARD.exec(flag ?? "");
  return found !== null && Number(found[1]) <= Number(found[2])
    ? `${found[1]}/${found[2]}`
    : undefined;
};

const PARTITION = /^--partition=(hash|count):([1-9][0-9]*)\/([1-9][0-9]*)$/u;

export const parsePartition = (flag) => {
  const found = PARTITION.exec(flag ?? "");
  return found !== null && Number(found[2]) <= Number(found[3])
    ? `${found[1]}:${found[2]}/${found[3]}`
    : undefined;
};

const KINDS = ["node", "nextest"];

const NODE_FIELDS = ["file", "name", "triggers", "reason"];

const NEXTEST_FIELDS = ["binary", "name", "triggers", "reason"];

const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\/]/gu, "\\$&");

const binaryPackage = (binary) => binary.split("::")[0];

const workspaceMembers = (root) => {
  const manifestPath = join(root, "Cargo.toml");
  if (!existsSync(manifestPath)) return [];
  const text = readFileSync(manifestPath, "utf8");
  const block = /\[workspace\][\s\S]*?members\s*=\s*\[([\s\S]*?)\]/u.exec(text);
  if (block === null) return [];
  return [...block[1].matchAll(/"([^"]+)"/gu)].map((match) => match[1]);
};

const packageDirectory = (root, name) => {
  for (const member of workspaceMembers(root)) {
    const manifestPath = join(root, member, "Cargo.toml");
    if (!existsSync(manifestPath)) continue;
    const text = readFileSync(manifestPath, "utf8");
    if (new RegExp(`^name\\s*=\\s*"${escaped(name)}"$`, "mu").test(text)) {
      return join(root, member);
    }
  }
  return name === "xtask" ? join(root, "crates/xtask") : undefined;
};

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

const rustTestExists = (root, entry) => {
  const directory = packageDirectory(root, binaryPackage(entry.binary));
  if (directory === undefined) return false;
  const target = entry.binary.includes("::")
    ? entry.binary.slice(entry.binary.indexOf("::") + 2)
    : undefined;
  const last = entry.name.split("::").at(-1);
  const pattern = new RegExp(`#\\[test\\]\\s*fn ${escaped(last)}\\(\\)`, "u");
  if (target !== undefined && !target.startsWith("bin/")) {
    const rootFile = join(directory, "tests", `${target}.rs`);
    const targetDir = join(directory, "tests", target);
    const mainFile = join(targetDir, "main.rs");
    if (!existsSync(rootFile) && !existsSync(mainFile)) return false;
    const files = [
      ...(existsSync(rootFile) ? [rootFile] : []),
      ...(existsSync(targetDir) && statSync(targetDir).isDirectory()
        ? rustFiles(targetDir)
        : []),
    ];
    return files.some((file) => pattern.test(readFileSync(file, "utf8")));
  }
  const folders = ["src", "tests"]
    .map((sub) => join(directory, sub))
    .filter((folder) => existsSync(folder));
  if (folders.length === 0) return false;
  return folders.some((folder) =>
    rustFiles(folder).some((file) => pattern.test(readFileSync(file, "utf8"))),
  );
};

const nodeTestExists = (root, entry) =>
  existsSync(join(root, entry.file)) &&
  new RegExp(
    `(?:^|[^A-Za-z0-9_])(?:test|sandboxTest)\\(\\s*${escaped(JSON.stringify(entry.name))}`,
    "u",
  ).test(readFileSync(join(root, entry.file), "utf8"));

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
      ...(rustTestExists(root, entry)
        ? []
        : [`${label}: ${entry.binary}에 테스트 ${entry.name}가 없다`]),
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

export const triggered = (manifest, entry, changed, imports) => {
  if (imports?.problem !== undefined) return true;
  const triggers = [
    ...expandTriggers(manifest, entry),
    ...(imports?.files ?? []),
  ];
  return changed.some((path) =>
    triggers.some((trigger) => path.startsWith(trigger)),
  );
};

const PARSED_MODULE = /\.m?js$/u;

const REQUESTS_SCRIPT = [
  'const { SourceTextModule } = require("node:vm");',
  'const { readFileSync } = require("node:fs");',
  "const found = {};",
  "for (const file of process.argv.slice(1)) {",
  "  try {",
  '    const parsed = new SourceTextModule(readFileSync(file, "utf8"), { identifier: file });',
  "    found[file] = (parsed.moduleRequests ?? parsed.dependencySpecifiers.map((specifier) => ({ specifier }))).map((request) => request.specifier);",
  "  } catch (error) {",
  "    found[file] = { problem: String(error) };",
  "  }",
  "}",
  "process.stdout.write(JSON.stringify(found));",
].join("\n");

export const moduleRequests = (root, files) => {
  const run = spawnSync(
    process.execPath,
    [
      "--experimental-vm-modules",
      "--no-warnings",
      "-e",
      REQUESTS_SCRIPT,
      ...files,
    ],
    { cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  );
  if (run.status !== 0)
    return Object.fromEntries(
      files.map((file) => [
        file,
        { problem: `import를 읽지 못했다: ${run.stderr.trim()}` },
      ]),
    );
  return JSON.parse(run.stdout);
};

const localTarget = (root, from, specifier) => {
  if (specifier.startsWith("node:")) return { skip: true };
  if (!specifier.startsWith("./") && !specifier.startsWith("../"))
    return /^[a-z@]/iu.test(specifier)
      ? { skip: true }
      : { problem: `${from}: 따라갈 수 없는 import ${specifier}` };
  const target = normalize(join(dirname(from), specifier))
    .split(sep)
    .join("/");
  if (target.startsWith("../") || !existsSync(join(root, target)))
    return { problem: `${from}: import ${specifier}를 저장소에서 찾지 못했다` };
  return { file: target };
};

export const importClosures = (root, files, requests = moduleRequests) => {
  const seen = new Map();
  let pending = [...new Set(files)];
  while (pending.length > 0) {
    const parsed = requests(
      root,
      pending.filter((file) => PARSED_MODULE.test(file)),
    );
    const next = [];
    for (const file of pending) {
      const specifiers = PARSED_MODULE.test(file) ? parsed[file] : [];
      if (!Array.isArray(specifiers)) {
        seen.set(file, {
          problem: specifiers?.problem ?? `${file}: import를 읽지 못했다`,
        });
        continue;
      }
      const targets = specifiers.map((specifier) =>
        localTarget(root, file, specifier),
      );
      seen.set(file, { targets });
      for (const target of targets)
        if (target.file !== undefined && !seen.has(target.file))
          next.push(target.file);
    }
    pending = [...new Set(next)].filter((file) => !seen.has(file));
  }
  const closure = (file) => {
    const files = new Set();
    const problems = [];
    const queue = [file];
    while (queue.length > 0) {
      const current = queue.shift();
      const known = seen.get(current);
      if (known.problem !== undefined) problems.push(known.problem);
      for (const target of known.targets ?? []) {
        if (target.problem !== undefined) problems.push(target.problem);
        if (target.file !== undefined && !files.has(target.file)) {
          files.add(target.file);
          queue.push(target.file);
        }
      }
    }
    return problems.length > 0
      ? { problem: problems.join("; ") }
      : { files: [...files].sort() };
  };
  return Object.fromEntries(
    [...new Set(files)].map((file) => [file, closure(file)]),
  );
};

const modulesUnder = (root, path) => {
  const full = join(root, path);
  if (!existsSync(full)) return [];
  if (!statSync(full).isDirectory())
    return PARSED_MODULE.test(path) ? [path] : [];
  return readdirSync(full, { withFileTypes: true })
    .filter((entry) => entry.name !== "node_modules")
    .flatMap((entry) =>
      modulesUnder(
        root,
        `${path.replace(/\/$/u, "")}/${entry.name}${entry.isDirectory() ? "/" : ""}`,
      ),
    );
};

export const closureRoots = (root, manifest, entry) =>
  [
    ...new Set([
      entry.file,
      ...expandTriggers(manifest, entry)
        .filter((path) => path !== MANIFEST_FILE && path !== RUNNER_FILE)
        .flatMap((path) => modulesUnder(root, path)),
    ]),
  ].sort();

export const entryImports = (
  root,
  manifest,
  entries,
  requests = moduleRequests,
) => {
  const roots = new Map(
    entries.map((entry) => [entry.name, closureRoots(root, manifest, entry)]),
  );
  const closures = importClosures(root, [...roots.values()].flat(), requests);
  return Object.fromEntries(
    [...roots].map(([name, files]) => {
      const found = files.map((file) => closures[file]);
      const problems = found.flatMap((closure) =>
        closure.problem === undefined ? [] : [closure.problem],
      );
      return [
        name,
        problems.length > 0
          ? { problem: problems.join("; ") }
          : {
              files: [
                ...new Set(found.flatMap((closure) => closure.files)),
              ].sort(),
            },
      ];
    }),
  );
};

const gitLines = (root, args) => {
  const run = spawnSync("git", ["--no-replace-objects", ...args], {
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
  const chosen = (entry) =>
    triggered(manifest, entry, mode.changed, mode.imports?.[entry.name]);
  return {
    run: entries.filter(chosen),
    deferred: entries.filter((entry) => !chosen(entry)),
  };
};

const exactName = (name) => `/^${escaped(name)}$/`;

const globMatches = (glob, path) =>
  new RegExp(
    `^${glob
      .split("*")
      .map((part) => part.replace(/[.+?^${}()|[\]\\]/gu, "\\$&"))
      .join("[^/]*")}$`,
    "u",
  ).test(path);

const globFiles = (root, glob) => {
  const folder = glob.slice(0, glob.lastIndexOf("/"));
  return readdirSync(join(root, folder))
    .map((name) => `${folder}/${name}`)
    .filter((path) => globMatches(glob, path))
    .sort();
};

export const platformFiles = (
  files,
  macosFiles,
  platform,
  screenFiles = [],
  macosRustFiles = [],
) => {
  if (platform === MACOS_ONLY || platform === MACOS_HOOKS) {
    return files.filter((file) => macosFiles.includes(file));
  }
  if (platform === MACOS_RUST_APP) {
    return files.filter((file) => macosRustFiles.includes(file));
  }
  if (platform === SCREEN_AUDIT) {
    return files.filter((file) => screenFiles.includes(file));
  }
  if (platform === LINUX_HOOKS) {
    return files.filter((file) => !macosFiles.includes(file));
  }
  return files.filter(
    (file) =>
      !macosFiles.includes(file) &&
      !screenFiles.includes(file) &&
      !macosRustFiles.includes(file),
  );
};

export const nodeArguments = (
  manifest,
  mode,
  glob,
  shard,
  files,
  weights = undefined,
) => {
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
  const weightedFiles =
    shard !== undefined && files !== undefined && weights !== undefined
      ? shardFiles(files, shard, weights)
      : undefined;
  if (weightedFiles !== undefined && weightedFiles.length === 0) {
    return { run: run.filter(inGlob), deferred: later, args: undefined };
  }
  const targetFiles = weightedFiles ?? files ?? [glob];
  return {
    run: run.filter(inGlob),
    deferred: later,
    args: [
      "--test",
      ...(shard === undefined || weightedFiles !== undefined
        ? []
        : [`--test-shard=${shard}`]),
      ...later.map((entry) => `--test-skip-pattern=${exactName(entry.name)}`),
      ...targetFiles,
    ],
  };
};

const nextestTest = (entry) =>
  `(binary_id(${entry.binary}) & test(=${entry.name}))`;

const scoped = (scope, expression) =>
  scope === undefined
    ? expression
    : expression === undefined
      ? scope
      : `(${scope}) & (${expression})`;

const filtered = (base, expression, partition = undefined) => [
  ...(expression === undefined ? base : [...base, "-E", expression]),
  ...(partition === undefined ? [] : ["--partition", partition]),
];

export const nextestArguments = (
  manifest,
  mode,
  scope,
  packageNames = undefined,
  partition = undefined,
  excludedPackages = undefined,
  cargoConfigArgs = [],
) => {
  const packages =
    packageNames === undefined
      ? undefined
      : Array.isArray(packageNames)
        ? packageNames
        : [packageNames];
  const excluded =
    excludedPackages === undefined
      ? undefined
      : Array.isArray(excludedPackages)
        ? excludedPackages
        : [excludedPackages];
  const scopedManifest =
    packages !== undefined
      ? {
          ...manifest,
          nextest: manifest.nextest.filter((entry) =>
            packages.includes(binaryPackage(entry.binary)),
          ),
        }
      : excluded !== undefined
        ? {
            ...manifest,
            nextest: manifest.nextest.filter(
              (entry) => !excluded.includes(binaryPackage(entry.binary)),
            ),
          }
        : manifest;
  const { run, deferred } = selection(scopedManifest, "nextest", mode);
  const base = [
    ...(packages !== undefined
      ? [
          "nextest",
          "run",
          ...packages.flatMap((name) => ["--package", name]),
          "--locked",
        ]
      : excluded !== undefined
        ? [
            "nextest",
            "run",
            "--workspace",
            "--locked",
            ...excluded.flatMap((name) => ["--exclude", name]),
          ]
        : ["nextest", "run", "--workspace", "--locked"]),
    ...cargoConfigArgs,
  ];
  if (mode.kind === "only-slow")
    return {
      run,
      deferred: [],
      args:
        run.length === 0
          ? undefined
          : filtered(
              base,
              scoped(scope, run.map(nextestTest).join(" | ")),
              partition,
            ),
    };
  return {
    run,
    deferred,
    args: filtered(
      base,
      scoped(
        scope,
        deferred.length === 0
          ? undefined
          : `not (${deferred.map(nextestTest).join(" | ")})`,
      ),
      partition,
    ),
  };
};

const NODE_PLATFORM_FLAGS = [
  MACOS_ONLY,
  MACOS_RUST_APP,
  PLATFORM_NEUTRAL,
  SCREEN_AUDIT,
  MACOS_HOOKS,
  LINUX_HOOKS,
];

const NEXTEST_SCOPE_FLAGS = [MACOS_ONLY, LINUX_XTASK, LINUX_TEST];

export const parseInvocation = (argv) => {
  const [selector, kind, ...rest] = argv;
  if (selector === undefined) return undefined;
  if (kind === "node" && rest.length >= 1 && rest.length <= 3) {
    const [glob, ...flags] = rest;
    const platform = NODE_PLATFORM_FLAGS.includes(flags[0])
      ? flags.shift()
      : undefined;
    const shard = flags.length === 1 ? parseShard(flags[0]) : undefined;
    return flags.length > 1 || (flags.length === 1 && shard === undefined)
      ? undefined
      : { selector, kind, glob, platform, shard };
  }
  if (kind === "nextest" && rest.length <= 2) {
    const flags = [...rest];
    const scopeFlag = NEXTEST_SCOPE_FLAGS.includes(flags[0])
      ? flags.shift()
      : undefined;
    const partition = flags.length === 1 ? parsePartition(flags[0]) : undefined;
    return flags.length > 1 || (flags.length === 1 && partition === undefined)
      ? undefined
      : {
          selector,
          kind,
          macosOnly: scopeFlag === MACOS_ONLY ? "yes" : "no",
          linuxXtask: scopeFlag === LINUX_XTASK ? "yes" : "no",
          linuxTest: scopeFlag === LINUX_TEST ? "yes" : "no",
          ...(partition === undefined ? {} : { partition }),
        };
  }
  return undefined;
};

const gitShowFile = (root, base, path) => {
  const run = spawnSync(
    "git",
    ["--no-replace-objects", "show", `${base}:${path}`],
    {
      cwd: root,
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    },
  );
  return run.status === 0 ? run.stdout : undefined;
};

export const normalizeCargoTomlWorkspaceVersion = (cargoTomlText) => {
  if (typeof cargoTomlText !== "string") return undefined;
  const normalized = cargoTomlText.replace(/\r\n/gu, "\n");
  const sections = normalized.split(/(?=^\[[^\n]*\]\s*$)/mu);
  let replaced = false;
  const rewritten = sections.map((section) => {
    if (!/^\[workspace\.package\]\s*(?:\n|$)/u.test(section)) return section;
    const next = section.replace(
      /^(\s*version\s*=\s*)"\d+\.\d+\.\d+"(\s*)$/mu,
      (_, prefix, suffix) => {
        replaced = true;
        return `${prefix}"<workspace>"${suffix}`;
      },
    );
    return next;
  });
  return replaced ? rewritten.join("") : undefined;
};

export const isWorkspaceVersionOnlyChange = (
  root,
  base,
  path,
  readBase = gitShowFile,
) => {
  if (path !== "Cargo.toml" && path !== "Cargo.lock") return false;
  const currentPath = join(root, path);
  if (!existsSync(currentPath)) return false;
  const before = readBase(root, base, path);
  if (typeof before !== "string") return false;
  const after = readFileSync(currentPath, "utf8");
  if (path === "Cargo.toml") {
    const beforeNormalized = normalizeCargoTomlWorkspaceVersion(before);
    const afterNormalized = normalizeCargoTomlWorkspaceVersion(after);
    return (
      beforeNormalized !== undefined &&
      afterNormalized !== undefined &&
      beforeNormalized === afterNormalized
    );
  }
  try {
    const members = readWorkspaceMemberNames(root);
    return (
      normalizeCargoLock(before, members) === normalizeCargoLock(after, members)
    );
  } catch {
    return false;
  }
};

export const filterVersionOnlyCargoChanges = (
  root,
  base,
  lines,
  readBase = gitShowFile,
) =>
  lines.filter(
    (path) => !isWorkspaceVersionOnlyChange(root, base, path, readBase),
  );

export const modeFor = (root, selector) => {
  if (selector === ONLY_SLOW) return { kind: "only-slow" };
  if (selector === "") return { kind: "everything", reason: "base가 없다" };
  const changed = changedFiles(root, selector);
  return changed.problem === undefined
    ? {
        kind: "gate",
        changed: filterVersionOnlyCargoChanges(root, selector, changed.lines),
      }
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
  const invocation = parseInvocation(argv);
  if (invocation === undefined || !KINDS.includes(invocation.kind)) {
    process.stderr.write(
      `사용법: node ${RUNNER_FILE} <기준 커밋|''|${ONLY_SLOW}> node '<글롭>' [${NODE_PLATFORM_FLAGS.join("|")}] [--shard=<k>/<n>] | node ${RUNNER_FILE} <기준 커밋|''|${ONLY_SLOW}> nextest [${NEXTEST_SCOPE_FLAGS.join("|")}]\n`,
    );
    return 2;
  }
  const {
    selector,
    kind,
    glob,
    platform,
    shard,
    macosOnly,
    linuxXtask,
    linuxTest,
    partition,
  } = invocation;
  const concurrency =
    kind === "node" ? concurrencyFlags(process.env) : { flags: [] };
  if (concurrency.problem !== undefined) {
    process.stderr.write(`slow-tests: ${concurrency.problem}\n`);
    return 2;
  }
  const manifest = readManifest(root);
  const problems = manifestProblems(manifest, root);
  if (problems.length > 0) {
    process.stderr.write(`${problems.join("\n")}\n`);
    return 1;
  }
  const found = modeFor(root, selector);
  const mode =
    kind === "node" && found.kind === "gate"
      ? {
          ...found,
          imports: entryImports(root, manifest, manifest.node),
        }
      : found;
  const nodeFiles =
    kind !== "node" || platform === undefined
      ? undefined
      : platform === MACOS_HOOKS || platform === LINUX_HOOKS
        ? platformFiles(
            globFiles(root, glob),
            readMacosHookTests(root),
            platform,
          )
        : platformFiles(
            globFiles(root, glob),
            readMacosAppTests(root),
            platform,
            readScreenAuditTests(root),
            readMacosRustAppTests(root),
          );
  const nodeWeights =
    kind === "node" && platform === SCREEN_AUDIT
      ? readScreenAuditWeights(root)
      : kind === "node" && platform === PLATFORM_NEUTRAL
        ? readAppLinuxWeights(root)
        : undefined;
  const exclusions =
    kind === "nextest" &&
    (macosOnly === "yes" || linuxXtask === "yes" || linuxTest === "yes")
      ? readExclusions(root)
      : undefined;
  const planned =
    kind === "node"
      ? nodeArguments(manifest, mode, glob, shard, nodeFiles, nodeWeights)
      : nextestArguments(
          manifest,
          mode,
          macosOnly === "yes"
            ? macosOnlyFilter(exclusions)
            : linuxXtask === "yes" || linuxTest === "yes"
              ? nextestFilter(exclusions)
              : undefined,
          macosOnly === "yes"
            ? macosUnifiedPackages(exclusions)
            : linuxXtask === "yes"
              ? "xtask"
              : undefined,
          partition,
          linuxTest === "yes"
            ? [...exclusions.crates.map((entry) => entry.name), "xtask"]
            : undefined,
          linuxTest === "yes"
            ? linuxTestCargoConfigArgs()
            : macosOnly === "yes"
              ? macosCargoConfigArgs()
              : [],
        );
  report(mode, planned);
  if (planned.args === undefined) return 0;
  return kind === "node"
    ? run(process.execPath, [...concurrency.flags, ...planned.args], root)
    : run("cargo", planned.args, root);
};

if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.cwd(), process.argv.slice(2));
}
