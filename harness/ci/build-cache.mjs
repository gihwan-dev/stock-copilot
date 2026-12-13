import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  appendFileSync,
  existsSync,
  lstatSync,
  readFileSync,
  readdirSync,
  rmSync,
  utimesSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  macosCargoConfigArgs,
  macosUnifiedPackages,
  readExclusions,
} from "./linux/exclusions.mjs";

export const OLD_TIME = new Date("2001-01-01T00:00:00Z");

export const CACHE_SCHEMA_VERSION = "v2";

export const CACHE_FLAVORS = [
  "linux-static",
  "linux-arch",
  "linux-test",
  "linux-test-xtask",
  "linux-coverage",
  "macos",
];

export const KEY_FORMAT = new RegExp(
  `^(?:${CACHE_FLAVORS.join("|")})-[0-9a-f]{64}-([0-9a-f]{40})$`,
  "u",
);

const PAGE_SIZE = 100;

const filled = (value) => typeof value === "string" && value !== "";

export const PRUNED_NAMES = new Set([
  "incremental",
  "cargo-timings",
  "tmp",
  "coverage",
  "S-01",
  "mutants.out",
  "mutants.out.old",
]);

export const PRUNED_SUFFIXES = [".profraw", ".profdata"];

const COMPILED_ARTIFACT_SUFFIXES = [".rlib", ".rmeta"];

const HASHED_DEP_ARTIFACT = /^([a-z0-9_]+)-([0-9a-f]{16})(?:\..+)?$/u;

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

export const MACOS_CACHE_PATHS = [
  "~/.cargo/registry/index",
  "~/.cargo/registry/cache",
  "~/.cargo/registry/src",
  "~/.cargo/git/db",
  "~/.cargo/bin/cargo-mutants",
  "~/.cargo/.crates.toml",
  "~/.cargo/.crates2.json",
  "target",
  "apps/desktop/src-tauri/gen",
  "apps/desktop/dist",
  "~/Library/pnpm/store",
];

const splitTomlSections = (text) =>
  String(text ?? "")
    .replace(/\r\n/gu, "\n")
    .split(/(?=^\[[^\n]*\]\s*$)/mu);

const stripTomlComments = (text) =>
  String(text ?? "").replace(/"(?:\\.|[^"\\])*"|#[^\n]*/gu, (match) =>
    match.startsWith("#") ? "" : match,
  );

const readWorkspaceMemberDirs = (root) => {
  const rootManifest = readFileSync(join(root, "Cargo.toml"), "utf8");
  const workspaceSection = splitTomlSections(rootManifest).find((section) =>
    /^\[workspace\]\s*(?:\n|$)/u.test(section),
  );
  if (workspaceSection === undefined) {
    throw new Error("Cargo.toml에 [workspace] 섹션이 없다");
  }
  const membersMatch = /^\s*members\s*=\s*\[([\s\S]*?)\]/mu.exec(
    stripTomlComments(workspaceSection),
  );
  if (membersMatch === null) {
    throw new Error("Cargo.toml에 [workspace].members 목록이 없다");
  }
  const memberDirs = [...membersMatch[1].matchAll(/"([^"]+)"/gu)].map(
    (match) => match[1],
  );
  if (memberDirs.length === 0) {
    throw new Error("Cargo.toml의 [workspace].members가 비어 있다");
  }
  return memberDirs;
};

const toSnake = (name) => name.replace(/-/gu, "_");

const sectionName = (section) =>
  /^\s*name\s*=\s*"([^"]+)"\s*$/mu.exec(stripTomlComments(section))?.[1];

const collectConventionBinaries = (directory) => {
  if (!existsSync(directory)) return [];
  const names = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (entry.isSymbolicLink()) continue;
    if (entry.isFile() && entry.name.endsWith(".rs")) {
      names.push(toSnake(entry.name.slice(0, -".rs".length)));
    } else if (
      entry.isDirectory() &&
      existsSync(join(directory, entry.name, "main.rs"))
    ) {
      names.push(toSnake(entry.name));
    }
  }
  return names;
};

export const readWorkspaceMemberNames = (root) => {
  const memberDirs = readWorkspaceMemberDirs(root);
  const names = new Set();
  for (const directory of memberDirs) {
    const manifestPath = join(root, directory, "Cargo.toml");
    const manifestText = readFileSync(manifestPath, "utf8");
    const packageSection = splitTomlSections(manifestText).find((section) =>
      /^\[package\]\s*(?:\n|$)/u.test(section),
    );
    const name =
      packageSection === undefined ? undefined : sectionName(packageSection);
    if (name === undefined) {
      throw new Error(`${directory}/Cargo.toml에 [package].name이 없다`);
    }
    names.add(name);
  }
  return names;
};

export const readWorkspaceTargetPrefixes = (root) => {
  const memberDirs = readWorkspaceMemberDirs(root);
  const libraryPrefixes = new Set();
  const binaryPrefixes = new Set();
  for (const directory of memberDirs) {
    const memberRoot = join(root, directory);
    const manifestText = readFileSync(join(memberRoot, "Cargo.toml"), "utf8");
    const sections = splitTomlSections(manifestText);
    let packageName;
    for (const section of sections) {
      if (/^\[package\]\s*(?:\n|$)/u.test(section)) {
        packageName = sectionName(section);
      } else if (/^\[lib\]\s*(?:\n|$)/u.test(section)) {
        const libName = sectionName(section);
        if (libName !== undefined) libraryPrefixes.add(toSnake(libName));
      } else if (/^\[\[(?:bin|test)\]\]\s*(?:\n|$)/u.test(section)) {
        const targetName = sectionName(section);
        if (targetName !== undefined) binaryPrefixes.add(toSnake(targetName));
      }
    }
    if (packageName === undefined) {
      throw new Error(`${directory}/Cargo.toml에 [package].name이 없다`);
    }
    const snakePackage = toSnake(packageName);
    libraryPrefixes.add(snakePackage);
    binaryPrefixes.add(snakePackage);
    for (const target of collectConventionBinaries(
      join(memberRoot, "src", "bin"),
    )) {
      binaryPrefixes.add(target);
    }
    for (const target of collectConventionBinaries(join(memberRoot, "tests"))) {
      binaryPrefixes.add(target);
    }
  }
  return { libraryPrefixes, binaryPrefixes };
};

export const normalizeCargoLock = (lockText, workspaceMembers = new Set()) => {
  if (typeof lockText !== "string") return "";
  const normalized = lockText.replace(/\r\n/gu, "\n");
  const members =
    workspaceMembers instanceof Set
      ? workspaceMembers
      : new Set(workspaceMembers ?? []);
  const sections = splitTomlSections(normalized);
  if (sections.length < 2) return normalized;
  const localVersions = new Map();
  const parsed = sections.map((block) => {
    const isPackage = /^\[\[package\]\]\s*\n/u.test(block);
    if (!isPackage) {
      return { block, isPackage: false, isLocal: false };
    }
    const nameMatch = /^name = "([^"]+)"$/mu.exec(block);
    const versionMatch = /^version = "([^"]+)"$/mu.exec(block);
    const hasSource = /^source = /mu.test(block);
    const hasChecksum = /^checksum = /mu.test(block);
    const isLocal =
      nameMatch !== null &&
      versionMatch !== null &&
      !hasSource &&
      !hasChecksum &&
      members.has(nameMatch[1]);
    if (isLocal) {
      const name = nameMatch[1];
      const versions = localVersions.get(name) ?? new Set();
      versions.add(versionMatch[1]);
      localVersions.set(name, versions);
    }
    return { block, isPackage: true, isLocal };
  });
  const rewriteDependencies = (block) =>
    block.replace(
      /^ "([^" ]+) ([^" ]+)"(,?)$/gmu,
      (full, name, version, comma) =>
        localVersions.get(name)?.has(version)
          ? ` "${name} <workspace>"${comma}`
          : full,
    );
  return parsed
    .map(({ block, isPackage, isLocal }) => {
      if (!isPackage) return block;
      const own = isLocal
        ? block.replace(/^version = "[^"]+"$/mu, 'version = "<workspace>"')
        : block;
      return rewriteDependencies(own);
    })
    .join("");
};

export const extractCargoProfileConfig = (cargoTomlText) =>
  splitTomlSections(cargoTomlText)
    .filter((section) => /^\[profile(?:\.[^\]]+)?\]\s*(?:\n|$)/u.test(section))
    .map((section) => section.trim())
    .join("\n\n");

export const extractProfileEnvFlags = (environment = {}) =>
  Object.entries(environment ?? {})
    .filter(
      ([key, value]) =>
        (key === "RUSTFLAGS" || key.startsWith("CARGO_PROFILE_")) &&
        typeof value === "string" &&
        value !== "",
    )
    .sort(([left], [right]) => left.localeCompare(right))
    .map(([key, value]) => `${key}=${value}`)
    .join("\n");

const envAttributeAssignments = (line) => {
  const pattern =
    /\benv\(\s*(?:"(RUSTFLAGS|CARGO_PROFILE_[^"]+)"|'(RUSTFLAGS|CARGO_PROFILE_[^']+)')\s*,\s*(?:"([^"]*)"|'([^']*)')\s*\)/gu;
  return [...line.matchAll(pattern)].map((match) => {
    const key = match[1] ?? match[2];
    const value = match[3] ?? match[4];
    return `${key}=${value}`;
  });
};

export const extractJustfileCompileFlags = (
  justfileText,
  recipeNames = undefined,
) => {
  const text = String(justfileText ?? "").replace(/\r\n/gu, "\n");
  const lines = text.split("\n");
  const globals = lines
    .map((line) => line.trim())
    .filter((line) =>
      /^export (?:RUSTFLAGS|CARGO_PROFILE_[A-Z0-9_]+)\s*:=/u.test(line),
    );
  const targets = Array.isArray(recipeNames)
    ? recipeNames.filter((name) => typeof name === "string" && name !== "")
    : typeof recipeNames === "string" && recipeNames !== ""
      ? [recipeNames]
      : [];
  const recipeFlags = [];
  for (const recipeName of targets) {
    const escaped = recipeName.replace(/[.*+?^${}()|[\]\\]/gu, "\\$&");
    const headerPattern = new RegExp(`^@?${escaped}(?:\\s|:)`, "u");
    const recipeIndex = lines.findIndex((line) => headerPattern.test(line));
    if (recipeIndex < 0) {
      throw new Error(`justfile에서 레시피 ${recipeName}을 찾지 못했다`);
    }
    const own = [];
    for (let cursor = recipeIndex - 1; cursor >= 0; cursor -= 1) {
      const trimmed = lines[cursor].trim();
      if (!trimmed.startsWith("[")) break;
      const entries = envAttributeAssignments(trimmed).map(
        (assignment) => `${recipeName}:${assignment}`,
      );
      if (entries.length > 0) own.unshift(...entries);
    }
    recipeFlags.push(...own);
  }
  return [...globals, ...recipeFlags].join("\n");
};

export const extractLinuxTestProfileFlags = (slowTestsSource) => {
  const text = String(slowTestsSource ?? "").replace(/\r\n/gu, "\n");
  const packagesBlock =
    /export const LINUX_TEST_OPTIMIZED_PACKAGES\s*=\s*\[[\s\S]*?\];/u.exec(
      text,
    )?.[0] ?? "";
  const profileLines = text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.includes("profile.dev.package."));
  if (packagesBlock === "" || profileLines.length === 0) {
    throw new Error(
      "slow-tests.mjs에서 Linux 테스트 프로파일 최적화 설정을 찾지 못했다",
    );
  }
  return [packagesBlock, ...profileLines].join("\n");
};

export const extractCoverageProfileFlags = (coverageSource) => {
  const text = String(coverageSource ?? "").replace(/\r\n/gu, "\n");
  const packagesBlock =
    /pub\(crate\)\s+const\s+COVERAGE_OPTIMIZED_EXTERNAL_PACKAGES[\s\S]*?\];/u.exec(
      text,
    )?.[0] ?? "";
  const profileLines = text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.includes("profile.dev.package."));
  if (packagesBlock === "" || profileLines.length === 0) {
    throw new Error(
      "coverage_check.rs에서 커버리지 외부 최적화 설정을 찾지 못했다",
    );
  }
  return [packagesBlock, ...profileLines].join("\n");
};

export const extractMacosProfileFlags = (exclusionsSource) => {
  const text = String(exclusionsSource ?? "").replace(/\r\n/gu, "\n");
  const packagesBlock =
    /export const MACOS_OPTIMIZED_EXTERNAL_PACKAGES\s*=\s*\[[\s\S]*?\];/u.exec(
      text,
    )?.[0] ?? "";
  const profileLines = text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.includes("profile.dev.package."));
  if (packagesBlock === "" || profileLines.length === 0) {
    throw new Error("exclusions.mjs에서 macOS 외부 최적화 설정을 찾지 못했다");
  }
  return [packagesBlock, ...profileLines].join("\n");
};

export const computeLockHash = ({
  lockText,
  workspaceMembers = new Set(),
  toolchainText,
  toolsText,
  profileConfig = "",
  compileFlags = "",
  schemaVersion = CACHE_SCHEMA_VERSION,
  paths = CACHE_PATHS,
  extra = "",
}) =>
  createHash("sha256")
    .update(
      JSON.stringify([
        schemaVersion,
        [...paths],
        normalizeCargoLock(lockText, workspaceMembers),
        toolchainText,
        toolsText,
        profileConfig,
        compileFlags,
        extra,
      ]),
      "utf8",
    )
    .digest("hex");

export const lockHashes = (root, environment = {}) => {
  const lockText = readFileSync(join(root, "Cargo.lock"), "utf8");
  const cargoTomlText = readFileSync(join(root, "Cargo.toml"), "utf8");
  const workspaceMembers = readWorkspaceMemberNames(root);
  const toolchainText = readFileSync(join(root, "rust-toolchain.toml"), "utf8");
  const toolsText = readFileSync(join(root, "harness/ci/tools.json"), "utf8");
  const justfileText = readFileSync(join(root, "justfile"), "utf8");
  const slowTestsSource = readFileSync(
    join(root, "harness/ci/slow-tests.mjs"),
    "utf8",
  );
  const coverageSource = readFileSync(
    join(root, "crates/xtask/src/coverage_check.rs"),
    "utf8",
  );
  const exclusionsSource = readFileSync(
    join(root, "harness/ci/linux/exclusions.mjs"),
    "utf8",
  );
  const profileConfig = extractCargoProfileConfig(cargoTomlText);
  const envFlags = extractProfileEnvFlags(environment);
  const flagsFor = (recipeNames) =>
    [extractJustfileCompileFlags(justfileText, recipeNames), envFlags]
      .filter((item) => item !== "")
      .join("\n");
  const base = {
    lockText,
    workspaceMembers,
    toolchainText,
    toolsText,
    profileConfig,
  };
  return {
    hash: computeLockHash({
      ...base,
      compileFlags: flagsFor(["linux-clippy-check", "linux-arch-check"]),
    }),
    linux_test_hash: computeLockHash({
      ...base,
      compileFlags: flagsFor("linux-test-part"),
      extra: extractLinuxTestProfileFlags(slowTestsSource),
    }),
    linux_test_xtask_hash: computeLockHash({
      ...base,
      compileFlags: flagsFor("linux-test-xtask-part"),
    }),
    linux_coverage_hash: computeLockHash({
      ...base,
      compileFlags: flagsFor("coverage-check"),
      extra: extractCoverageProfileFlags(coverageSource),
    }),
    macos_hash: computeLockHash({
      ...base,
      paths: MACOS_CACHE_PATHS,
      compileFlags: flagsFor([
        "gate-macos",
        "clippy-packages",
        "test-diff-macos",
      ]),
      extra: [
        macosUnifiedPackages(readExclusions(root)).join(","),
        extractMacosProfileFlags(exclusionsSource),
        macosCargoConfigArgs().join(" "),
      ].join("\n"),
    }),
  };
};

const writeLockHashes = (root, environment) => {
  if (!filled(environment.GITHUB_OUTPUT)) return;
  const hashes = lockHashes(root, environment);
  for (const [name, value] of Object.entries(hashes)) {
    appendFileSync(environment.GITHUB_OUTPUT, `${name}=${value}\n`);
  }
};

export const commitFromKey = (key) => KEY_FORMAT.exec(key ?? "")?.[1];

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

const cachePage = (repository, query, page) => {
  const run = spawnSync(
    "gh",
    [
      "api",
      "--method",
      "GET",
      `repos/${repository}/actions/caches`,
      "-f",
      query,
      "-F",
      `per_page=${PAGE_SIZE}`,
      "-F",
      `page=${page}`,
    ],
    { encoding: "utf8", maxBuffer: 16 * 1024 * 1024 },
  );
  if (run.status !== 0) return undefined;
  try {
    const parsed = JSON.parse(run.stdout);
    return Array.isArray(parsed?.actions_caches)
      ? parsed.actions_caches
      : undefined;
  } catch {
    return undefined;
  }
};

export const allPages = (readPage) => {
  const entries = [];
  for (let page = 1; ; page += 1) {
    const found = readPage(page);
    if (found === undefined) return undefined;
    entries.push(...found);
    if (found.length < PAGE_SIZE) return { actions_caches: entries };
  }
};

const cacheListing = (repository, query) =>
  allPages((page) => cachePage(repository, query, page));

export const MERGE_REF_PREFIX = "refs/heads/merge/";

const COMMIT = /^[0-9a-f]{40}$/u;

export const SHA_PREFIX_LENGTH = 12;

export const refProblem = (ref, sha) => {
  if (!filled(ref)) return "현재 ref를 알 수 없다";
  if (ref === TRUSTED_REF) return undefined;
  if (!filled(sha) || !COMMIT.test(sha)) return "현재 커밋 SHA를 알 수 없다";
  const name = ref.startsWith(MERGE_REF_PREFIX)
    ? ref.slice(MERGE_REF_PREFIX.length)
    : "";
  const suffix = `-${sha.slice(0, SHA_PREFIX_LENGTH)}`;
  return name.length > suffix.length && name.endsWith(suffix)
    ? undefined
    : `${ref}는 master도 아니고 이름이 "${suffix}"(커밋 SHA 앞 ${SHA_PREFIX_LENGTH}자)로 끝나는 merge/** 브랜치도 아니다`;
};

export const guardProblem = (ref, sha, listing) => {
  const problem = refProblem(ref, sha);
  if (problem !== undefined) return problem;
  if (ref === TRUSTED_REF) return undefined;
  const entries = Array.isArray(listing?.actions_caches)
    ? listing.actions_caches
    : undefined;
  if (entries === undefined) return "캐시 목록을 읽지 못했다";
  const own = entries.filter((entry) => entry?.ref === ref);
  return own.length === 0
    ? undefined
    : `현재 ref ${ref}에 캐시 ${own.length}개가 있다. master 밖에는 저장 단계가 없다`;
};

export const guard = (environment, listing = cacheListing, root = repoRoot) => {
  const ref = environment.GITHUB_REF;
  const sha = environment.GITHUB_SHA;
  const problem = guardProblem(
    ref,
    sha,
    refProblem(ref, sha) === undefined && ref !== TRUSTED_REF
      ? listing(environment.GITHUB_REPOSITORY ?? "", `ref=${ref}`)
      : undefined,
  );
  const allowed = problem === undefined ? "yes" : "no";
  if (filled(environment.GITHUB_OUTPUT)) {
    appendFileSync(environment.GITHUB_OUTPUT, `allowed=${allowed}\n`);
    writeLockHashes(root, environment);
  }
  process.stdout.write(
    problem === undefined
      ? "build-cache: 현재 ref에서 빌드 캐시를 복원한다\n"
      : `build-cache: ${problem}. 빌드 캐시를 복원하지 않고 캐시 없이 돈다\n`,
  );
  return 0;
};

const ALL_DISCARD_PATHS = [...new Set([...CACHE_PATHS, ...MACOS_CACHE_PATHS])];

const discard = (root, home) =>
  ALL_DISCARD_PATHS.forEach((path) =>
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
  if (filled(key)) {
    const problem =
      commitFromKey(key) === undefined
        ? `복원한 키 ${key}가 정해진 형식이 아니다`
        : provenanceProblem(
            key,
            listing(environment.GITHUB_REPOSITORY ?? "", `key=${key}`),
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

export const prunable = (name, isDirectory, { dropLlvmCov = false } = {}) =>
  isDirectory
    ? PRUNED_NAMES.has(name) ||
      name.startsWith("screen-audit-") ||
      name.endsWith(".dSYM") ||
      (dropLlvmCov && name === "llvm-cov-target")
    : PRUNED_SUFFIXES.some((suffix) => name.endsWith(suffix));

export const STALE_ARTIFACT_WINDOW_MS = 30 * 60 * 1000;

export const MAX_ACTIVE_HASHES_PER_CRATE = 8;

const normalizeTargetPrefixes = (workspaceTargets) => {
  if (
    workspaceTargets !== null &&
    typeof workspaceTargets === "object" &&
    !(workspaceTargets instanceof Set) &&
    !Array.isArray(workspaceTargets)
  ) {
    return {
      libraryPrefixes: new Set(
        [...(workspaceTargets.libraryPrefixes ?? [])].map(toSnake),
      ),
      binaryPrefixes: new Set(
        [...(workspaceTargets.binaryPrefixes ?? [])].map(toSnake),
      ),
    };
  }
  const unified = new Set([...(workspaceTargets ?? [])].map(toSnake));
  return { libraryPrefixes: unified, binaryPrefixes: unified };
};

export const pruneStaleWorkspaceDeps = (
  depsDir,
  workspaceTargets,
  {
    activeWindowMs = STALE_ARTIFACT_WINDOW_MS,
    maxHashesPerCrate = MAX_ACTIVE_HASHES_PER_CRATE,
  } = {},
) => {
  if (!existsSync(depsDir)) return 0;
  const { libraryPrefixes, binaryPrefixes } =
    normalizeTargetPrefixes(workspaceTargets);
  if (libraryPrefixes.size === 0 && binaryPrefixes.size === 0) return 0;
  const groups = new Map();
  for (const entry of readdirSync(depsDir, { withFileTypes: true })) {
    if (entry.isDirectory() || entry.isSymbolicLink()) continue;
    const match = HASHED_DEP_ARTIFACT.exec(entry.name);
    if (match === null) continue;
    const [, stem, hash] = match;
    const matchesLib =
      stem.startsWith("lib") && libraryPrefixes.has(stem.slice(3));
    const matchesBin = binaryPrefixes.has(stem);
    if (!matchesLib && !matchesBin) continue;
    const full = join(depsDir, entry.name);
    const mtimeMs = lstatSync(full).mtimeMs;
    const byHash = groups.get(stem) ?? new Map();
    const bucket = byHash.get(hash) ?? {
      hash,
      maxMtimeMs: -Infinity,
      files: [],
    };
    bucket.files.push(full);
    if (mtimeMs > bucket.maxMtimeMs) bucket.maxMtimeMs = mtimeMs;
    byHash.set(hash, bucket);
    groups.set(stem, byHash);
  }
  let removed = 0;
  for (const byHash of groups.values()) {
    if (byHash.size <= maxHashesPerCrate) continue;
    const ordered = [...byHash.values()].sort(
      (left, right) =>
        right.maxMtimeMs - left.maxMtimeMs ||
        (left.hash < right.hash ? 1 : left.hash > right.hash ? -1 : 0),
    );
    const cutoff = ordered[0].maxMtimeMs - activeWindowMs;
    for (let index = maxHashesPerCrate; index < ordered.length; index += 1) {
      const bucket = ordered[index];
      if (bucket.maxMtimeMs < cutoff) {
        for (const full of bucket.files) {
          rmSync(full, { force: true });
          removed += 1;
        }
      }
    }
  }
  return removed;
};

const pruneUnder = (directory, depth, options) =>
  readdirSync(directory, { withFileTypes: true }).reduce((count, entry) => {
    const full = join(directory, entry.name);
    if (entry.isSymbolicLink()) return count;
    if (prunable(entry.name, entry.isDirectory(), options)) {
      rmSync(full, { recursive: true, force: true });
      return count + 1;
    }
    return entry.isDirectory() && depth > 0
      ? count + pruneUnder(full, depth - 1, options)
      : count;
  }, 0);

export const hasCompiledDependencies = (root) => {
  const deps = join(root, "target", "debug", "deps");
  if (!existsSync(deps)) return false;
  try {
    return readdirSync(deps, { withFileTypes: true }).some(
      (entry) =>
        !entry.isDirectory() &&
        !entry.isSymbolicLink() &&
        COMPILED_ARTIFACT_SUFFIXES.some((suffix) =>
          entry.name.endsWith(suffix),
        ),
    );
  } catch {
    return false;
  }
};

const cleanWorkspaceCrates = (root) => {
  const run = spawnSync(
    "cargo",
    ["clean", "--locked", "--offline", "--workspace"],
    { cwd: root, stdio: "inherit" },
  );
  return run.status ?? 1;
};

const writeReady = (environment, ready) => {
  if (filled(environment.GITHUB_OUTPUT))
    appendFileSync(environment.GITHUB_OUTPUT, `ready=${ready}\n`);
};

export const prune = (
  root,
  environment = {},
  runClean = cleanWorkspaceCrates,
  hashRoot = existsSync(join(root, "Cargo.lock")) ? root : undefined,
) => {
  const target = join(root, "target");
  const hasOutcome = Object.hasOwn(environment, "CHECK_OUTCOME");
  const dropLlvmCov = hasOutcome || environment.DROP_LLVM_COV === "yes";
  if (!hasOutcome) {
    const removed = existsSync(target)
      ? pruneUnder(target, 3, { dropLlvmCov })
      : 0;
    if (hashRoot !== undefined) writeLockHashes(hashRoot, environment);
    process.stdout.write(`build-cache: 저장 전에 ${removed}개를 지웠다\n`);
    return 0;
  }
  const outcome = environment.CHECK_OUTCOME;
  if (outcome !== "success" && outcome !== "failure") {
    writeReady(environment, "no");
    process.stdout.write(
      `build-cache: 검사 단계 결과(${outcome || "없음"})로 캐시를 저장하지 않는다\n`,
    );
    return 0;
  }
  if (!hasCompiledDependencies(root)) {
    writeReady(environment, "no");
    process.stdout.write(
      "build-cache: 외부 의존성 빌드 산출물이 없어 캐시를 저장하지 않는다\n",
    );
    return 0;
  }
  if (outcome === "failure") {
    const status = runClean(root);
    if (status !== 0) {
      writeReady(environment, "no");
      process.stdout.write(
        "build-cache: 작업 공간 크레이트 정리에 실패해 실패 후 캐시를 저장하지 않는다\n",
      );
      return 0;
    }
  }
  let removed = existsSync(target) ? pruneUnder(target, 3, { dropLlvmCov }) : 0;
  if (outcome === "success" && hashRoot !== undefined) {
    removed += pruneStaleWorkspaceDeps(
      join(target, "debug", "deps"),
      readWorkspaceTargetPrefixes(hashRoot),
    );
  }
  if (!hasCompiledDependencies(root)) {
    writeReady(environment, "no");
    process.stdout.write(
      "build-cache: 정리 후 외부 의존성 빌드 산출물이 남아 있지 않아 캐시를 저장하지 않는다\n",
    );
    return 0;
  }
  writeReady(environment, "yes");
  if (hashRoot !== undefined) writeLockHashes(hashRoot, environment);
  process.stdout.write(
    outcome === "failure"
      ? `build-cache: 검사 실패 후 작업 공간 크레이트를 비우고 외부 의존성 캐시 저장을 준비했다(불필요 항목 ${removed}개 삭제)\n`
      : `build-cache: 저장 전에 ${removed}개를 지웠다\n`,
  );
  return 0;
};

const repoRoot = resolve(fileURLToPath(import.meta.url), "..", "..", "..");

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [mode, ...rest] = process.argv.slice(2);
  process.exitCode =
    mode === "restore" && rest.length === 0
      ? restore(repoRoot, process.env.CACHE_KEY, process.env)
      : mode === "guard" && rest.length === 0
        ? guard(process.env)
        : mode === "prune" && rest.length === 0
          ? prune(repoRoot, process.env)
          : (process.stderr.write(
              "사용법: node harness/ci/build-cache.mjs guard|restore|prune (guard는 GITHUB_REF·GITHUB_SHA·GITHUB_OUTPUT, restore는 CACHE_KEY, 둘 다 GH_TOKEN·GITHUB_REPOSITORY 환경 변수)\n",
            ),
            2);
}
