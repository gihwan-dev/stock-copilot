import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  existsSync,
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

const listFilesRecursive = (root, relativePath) => {
  const full = join(root, relativePath);
  if (!existsSync(full)) return [];
  const stat = lstatSync(full);
  if (stat.isSymbolicLink()) return [];
  if (!stat.isDirectory()) return [relativePath];
  return readdirSync(full, { withFileTypes: true })
    .filter((entry) => entry.name !== "node_modules")
    .sort((left, right) => left.name.localeCompare(right.name))
    .flatMap((entry) =>
      listFilesRecursive(root, `${relativePath}/${entry.name}`),
    );
};

export const hashTree = (root, paths) => {
  const hash = createHash("sha256");
  const files = [
    ...new Set(paths.flatMap((path) => listFilesRecursive(root, path))),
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
  const path = join(root, STAMP_FILE);
  if (!existsSync(path)) return undefined;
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
  const path = join(root, STAMP_FILE);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, `${JSON.stringify(stamp)}\n`);
};

const listRelativeFiles = (directory, prefix = "") => {
  if (!existsSync(directory)) return [];
  return readdirSync(directory, { withFileTypes: true })
    .sort((left, right) => left.name.localeCompare(right.name))
    .flatMap((entry) => {
      if (entry.isSymbolicLink()) return [];
      const rel = prefix === "" ? entry.name : `${prefix}/${entry.name}`;
      const full = join(directory, entry.name);
      return entry.isDirectory() ? listRelativeFiles(full, rel) : [rel];
    });
};

const pruneEmptyDirs = (directory, isRoot = true) => {
  if (!existsSync(directory)) return;
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (entry.isDirectory() && !entry.isSymbolicLink()) {
      pruneEmptyDirs(join(directory, entry.name), false);
    }
  }
  if (!isRoot && readdirSync(directory).length === 0) {
    rmSync(directory, { recursive: true, force: true });
  }
};

export const syncDirectoryPreserveMtime = (sourceDir, targetDir) => {
  mkdirSync(targetDir, { recursive: true });
  const sourceFiles = listRelativeFiles(sourceDir);
  const sourceSet = new Set(sourceFiles);
  const targetFiles = listRelativeFiles(targetDir);
  let written = 0;
  let unchanged = 0;
  let removed = 0;
  for (const rel of targetFiles) {
    if (!sourceSet.has(rel)) {
      rmSync(join(targetDir, rel), { force: true });
      removed += 1;
    }
  }
  pruneEmptyDirs(targetDir, true);
  for (const rel of sourceFiles) {
    const src = join(sourceDir, rel);
    const dst = join(targetDir, rel);
    const nextBytes = readFileSync(src);
    if (existsSync(dst) && !lstatSync(dst).isDirectory()) {
      const currentBytes = readFileSync(dst);
      if (currentBytes.equals(nextBytes)) {
        unchanged += 1;
        continue;
      }
    }
    mkdirSync(dirname(dst), { recursive: true });
    writeFileSync(dst, nextBytes);
    written += 1;
  }
  return { written, unchanged, removed };
};

const runVite = (root, outDir) =>
  spawnSync(
    "pnpm",
    ["-C", "apps/desktop", "exec", "vite", "build", "--outDir", outDir],
    { cwd: root, stdio: "inherit" },
  ).status ?? 1;

export const buildDist = (root, invokeVite = runVite) => {
  const distPath = join(root, DIST_DIR);
  const inputHash = hashTree(root, DIST_INPUT_PATHS);
  const stamp = readStamp(root);
  if (
    existsSync(join(distPath, "index.html")) &&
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
