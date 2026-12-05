import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { workspaceProblems } from "../../ts-deps/rules.mjs";

const repoRoot = join(
  dirname(fileURLToPath(import.meta.url)),
  "..",
  "..",
  "..",
);

test("the tracked workspace file passes and only esbuild builds are declined", () => {
  assert.deepEqual(
    workspaceProblems(
      readFileSync(join(repoRoot, "pnpm-workspace.yaml"), "utf8"),
    ),
    [],
  );
  assert.deepEqual(
    workspaceProblems(
      "packages:\n  - apps/desktop\nallowBuilds:\n  esbuild: false\n",
    ),
    [],
  );
});

test("workspace build approvals other than declining esbuild fail", () => {
  for (const yaml of [
    "packages:\n  - apps/desktop\nallowBuilds:\n  esbuild: true\n",
    "packages:\n  - apps/desktop\nallowBuilds:\n  esbuild: 'false'\n",
    "packages:\n  - apps/desktop\nallowBuilds:\n  other: false\n",
    "packages:\n  - apps/desktop\nallowBuilds:\n  esbuild: false\n  other: true\n",
    "packages:\n  esbuild: false\n",
    "esbuild: false\n",
    "allowBuilds: {}\n",
    "onlyBuiltDependencies:\n  - esbuild\n",
    "dangerouslyAllowAllBuilds: true\n",
  ]) {
    assert.notDeepEqual(workspaceProblems(yaml), [], yaml);
  }
});
