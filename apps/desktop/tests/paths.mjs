import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const desktopRoot = resolve(
  dirname(fileURLToPath(import.meta.url)),
  "..",
);
export const repoRoot = resolve(desktopRoot, "..", "..");
export const incrementalBuild = (project, compiler = "tsc") => [
  "--incremental",
  "--tsBuildInfoFile",
  `${project}.${compiler}.tsbuildinfo`,
];
