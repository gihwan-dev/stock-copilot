import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  lstatSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { mkdtempSync } from "./managed-temp.mjs";

export const DIST_DIR = "apps/desktop/dist";

export const STAMP_FILE = "target/.dist-stamp";

export const DIST_INPUT_PATHS = [
  "apps/desktop/design-tokens",
  "apps/desktop/index.html",
  "apps/desktop/package.json",
  "apps/desktop/public",
  "apps/desktop/src",
  "apps/desktop/tsconfig.json",
  "apps/desktop/vite.config.mjs",
  "design/fonts",
  "package.json",
  "pnpm-lock.yaml",
  "pnpm-workspace.yaml",
];

const lstatOrNull = (fullPath) => {
  try {
    return lstatSync(fullPath);
  } catch (error) {
    if (error?.code === "ENOENT") return null;
    throw error;
  }
};

const assertRealRoot = (root) => {
  const stat = lstatOrNull(root);
  if (stat === null || stat.isSymbolicLink() || !stat.isDirectory()) {
    throw new Error(`유효한 루트 디렉터리가 아니다: ${root}`);
  }
};

export const assertNoAncestorSymlinks = (root, relativePath) => {
  assertRealRoot(root);
  const segments = relativePath.split("/").filter((segment) => segment !== "");
  let current = root;
  for (const segment of segments.slice(0, -1)) {
    current = join(current, segment);
    const stat = lstatOrNull(current);
    if (stat === null) return;
    if (stat.isSymbolicLink()) {
      throw new Error(`중간 경로의 심볼릭 링크는 허용되지 않는다: ${current}`);
    }
    if (!stat.isDirectory()) {
      throw new Error(`중간 경로가 디렉터리가 아니다: ${current}`);
    }
  }
};

const listFilesStrict = (root, relativePath) => {
  assertNoAncestorSymlinks(root, relativePath);
  const full = join(root, relativePath);
  const stat = lstatOrNull(full);
  if (stat === null) return [];
  if (stat.isSymbolicLink()) {
    throw new Error(`심볼릭 링크는 허용되지 않는다: ${relativePath}`);
  }
  if (stat.isFile()) return [relativePath];
  if (!stat.isDirectory()) {
    throw new Error(
      `일반 파일이 아닌 특수 엔트리는 허용되지 않는다: ${relativePath}`,
    );
  }
  return readdirSync(full, { withFileTypes: true })
    .sort((left, right) => left.name.localeCompare(right.name))
    .flatMap((entry) => {
      const childRel = `${relativePath}/${entry.name}`;
      if (entry.isSymbolicLink()) {
        throw new Error(`심볼릭 링크는 허용되지 않는다: ${childRel}`);
      }
      if (!entry.isDirectory() && !entry.isFile()) {
        throw new Error(
          `일반 파일이 아닌 특수 엔트리는 허용되지 않는다: ${childRel}`,
        );
      }
      return listFilesStrict(root, childRel);
    });
};

export const hasUnsafeEntryInTree = (fullPath) => {
  const stat = lstatOrNull(fullPath);
  if (stat === null) return false;
  if (stat.isSymbolicLink()) return true;
  if (stat.isFile()) return false;
  if (!stat.isDirectory()) return true;
  for (const entry of readdirSync(fullPath, { withFileTypes: true })) {
    if (entry.isSymbolicLink()) return true;
    if (entry.isFile()) continue;
    if (entry.isDirectory()) {
      if (hasUnsafeEntryInTree(join(fullPath, entry.name))) return true;
      continue;
    }
    return true;
  }
  return false;
};

export const hashTree = (root, paths) => {
  const hash = createHash("sha256");
  const files = [
    ...new Set(paths.flatMap((path) => listFilesStrict(root, path))),
  ].sort();
  for (const file of files) {
    hash.update(file);
    hash.update("\0");
    hash.update(readFileSync(join(root, file)));
    hash.update("\0");
  }
  return hash.digest("hex");
};

export const readStamp = (root) => {
  assertNoAncestorSymlinks(root, STAMP_FILE);
  const path = join(root, STAMP_FILE);
  const stat = lstatOrNull(path);
  if (stat === null || stat.isSymbolicLink() || !stat.isFile()) {
    return undefined;
  }
  try {
    const parsed = JSON.parse(readFileSync(path, "utf8"));
    return typeof parsed?.inputs === "string" &&
      typeof parsed?.outputs === "string"
      ? parsed
      : undefined;
  } catch {
    return undefined;
  }
};

export const writeStamp = (root, stamp) => {
  assertNoAncestorSymlinks(root, STAMP_FILE);
  const path = join(root, STAMP_FILE);
  mkdirSync(dirname(path), { recursive: true });
  const stat = lstatOrNull(path);
  if (stat !== null && (stat.isSymbolicLink() || !stat.isFile())) {
    rmSync(path, { recursive: true, force: true });
  }
  writeFileSync(path, `${JSON.stringify(stamp)}\n`);
};

const listRelativeFilesStrict = (directory, prefix = "") => {
  const stat = lstatOrNull(directory);
  if (stat === null) return [];
  if (stat.isSymbolicLink()) {
    throw new Error(`심볼릭 링크는 허용되지 않는다: ${prefix || directory}`);
  }
  if (!stat.isDirectory()) {
    throw new Error(
      `일반 파일이 아닌 특수 엔트리는 허용되지 않는다: ${prefix || directory}`,
    );
  }
  return readdirSync(directory, { withFileTypes: true })
    .sort((left, right) => left.name.localeCompare(right.name))
    .flatMap((entry) => {
      const rel = prefix === "" ? entry.name : `${prefix}/${entry.name}`;
      if (entry.isSymbolicLink()) {
        throw new Error(`심볼릭 링크는 허용되지 않는다: ${rel}`);
      }
      const full = join(directory, entry.name);
      if (entry.isDirectory()) return listRelativeFilesStrict(full, rel);
      if (entry.isFile()) return [rel];
      throw new Error(`일반 파일이 아닌 특수 엔트리는 허용되지 않는다: ${rel}`);
    });
};

const cleanTargetTree = (directory, sourceSet, prefix = "") => {
  const stat = lstatOrNull(directory);
  if (stat === null || stat.isSymbolicLink() || !stat.isDirectory()) return 0;
  let removed = 0;
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const rel = prefix === "" ? entry.name : `${prefix}/${entry.name}`;
    const full = join(directory, entry.name);
    if (entry.isSymbolicLink()) {
      rmSync(full, { force: true });
      removed += 1;
      continue;
    }
    if (entry.isDirectory()) {
      removed += cleanTargetTree(full, sourceSet, rel);
      if (sourceSet.has(rel)) {
        rmSync(full, { recursive: true, force: true });
        removed += 1;
      }
      continue;
    }
    if (!entry.isFile() || !sourceSet.has(rel)) {
      rmSync(full, { force: true });
      removed += 1;
    }
  }
  return removed;
};

const pruneEmptyDirs = (directory, isRoot = true) => {
  const stat = lstatOrNull(directory);
  if (stat === null || stat.isSymbolicLink() || !stat.isDirectory()) return;
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (entry.isDirectory() && !entry.isSymbolicLink()) {
      pruneEmptyDirs(join(directory, entry.name), false);
    }
  }
  if (!isRoot && readdirSync(directory).length === 0) {
    rmSync(directory, { recursive: true, force: true });
  }
};

const ensureCleanParentDirs = (targetDir, rel) => {
  const segments = rel.split("/").slice(0, -1);
  let current = targetDir;
  for (const segment of segments) {
    current = join(current, segment);
    const stat = lstatOrNull(current);
    if (stat === null) {
      mkdirSync(current);
    } else if (stat.isSymbolicLink() || !stat.isDirectory()) {
      rmSync(current, { recursive: true, force: true });
      mkdirSync(current);
    }
  }
};

export const syncDirectoryPreserveMtime = (sourceDir, targetDir) => {
  const sourceFiles = listRelativeFilesStrict(sourceDir);
  const sourceSet = new Set(sourceFiles);
  const targetStat = lstatOrNull(targetDir);
  let removed = 0;
  if (
    targetStat !== null &&
    (targetStat.isSymbolicLink() || !targetStat.isDirectory())
  ) {
    rmSync(targetDir, { recursive: true, force: true });
    removed += 1;
  }
  mkdirSync(targetDir, { recursive: true });
  removed += cleanTargetTree(targetDir, sourceSet);
  pruneEmptyDirs(targetDir, true);
  let written = 0;
  let unchanged = 0;
  for (const rel of sourceFiles) {
    const src = join(sourceDir, rel);
    const dst = join(targetDir, rel);
    const nextBytes = readFileSync(src);
    ensureCleanParentDirs(targetDir, rel);
    const dstStat = lstatOrNull(dst);
    if (dstStat !== null && dstStat.isFile() && !dstStat.isSymbolicLink()) {
      const currentBytes = readFileSync(dst);
      if (currentBytes.equals(nextBytes)) {
        unchanged += 1;
        continue;
      }
    } else if (dstStat !== null) {
      rmSync(dst, { recursive: true, force: true });
    }
    writeFileSync(dst, nextBytes);
    written += 1;
  }
  pruneEmptyDirs(targetDir, true);
  return { written, unchanged, removed };
};

const runVite = (root, outDir) =>
  spawnSync(
    "pnpm",
    ["-C", "apps/desktop", "exec", "vite", "build", "--outDir", outDir],
    { cwd: root, stdio: "inherit" },
  ).status ?? 1;

export const buildDist = (root, invokeVite = runVite) => {
  assertNoAncestorSymlinks(root, DIST_DIR);
  assertNoAncestorSymlinks(root, STAMP_FILE);
  const distPath = join(root, DIST_DIR);
  const inputHash = hashTree(root, DIST_INPUT_PATHS);
  const stamp = readStamp(root);
  const distStat = lstatOrNull(distPath);
  const distIsCleanDir =
    distStat !== null &&
    distStat.isDirectory() &&
    !distStat.isSymbolicLink() &&
    !hasUnsafeEntryInTree(distPath);
  const indexStat = distIsCleanDir
    ? lstatOrNull(join(distPath, "index.html"))
    : null;
  if (
    distIsCleanDir &&
    indexStat !== null &&
    indexStat.isFile() &&
    !indexStat.isSymbolicLink() &&
    stamp !== undefined &&
    stamp.inputs === inputHash &&
    stamp.outputs === hashTree(root, [DIST_DIR])
  ) {
    return { status: 0, skipped: true, written: 0, unchanged: 0, removed: 0 };
  }
  const stageRoot = mkdtempSync(join(tmpdir(), "stock-copilot-dist-"));
  const stageOut = join(stageRoot, "dist");
  try {
    const status = invokeVite(root, stageOut);
    if (status !== 0) {
      return { status, skipped: false, written: 0, unchanged: 0, removed: 0 };
    }
    assertNoAncestorSymlinks(root, DIST_DIR);
    assertNoAncestorSymlinks(root, STAMP_FILE);
    const synced = syncDirectoryPreserveMtime(stageOut, distPath);
    const outputHash = hashTree(root, [DIST_DIR]);
    writeStamp(root, { inputs: inputHash, outputs: outputHash });
    return { status: 0, skipped: false, ...synced };
  } finally {
    rmSync(stageRoot, { recursive: true, force: true });
  }
};

const repoRoot = resolve(fileURLToPath(import.meta.url), "..", "..", "..");

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const result = buildDist(repoRoot);
  process.exitCode = result.status;
}
