import assert from "node:assert/strict";
import test from "node:test";
import {
  readFileSync,
  writeFileSync,
  mkdirSync,
  rmSync,
  symlinkSync,
} from "node:fs";
import { mkdtempSync } from "../../../harness/ci/test-temp.mjs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import { compile } from "tailwindcss";
import ts from "typescript";
import { verifyIndependent } from "./ds-independent.mjs";

const root = fileURLToPath(new URL("../../../", import.meta.url));
const read = (path) => readFileSync(join(root, path), "utf8");
const cssPath = "apps/desktop/src/shared/ds/tokens.css";
const tsPath = "apps/desktop/src/shared/ds/tokens.ts";
const inputPath = "apps/desktop/design-tokens/tokens.json";
const cases = JSON.parse(read("harness/ds-tokens/utility-cases.json"));
const selector = (name) => `.${name.replace(/[@:]/gu, "\\$&")} {`;
const generator = (cwd, args = []) =>
  spawnSync(
    "cargo",
    [
      "run",
      "--locked",
      "--quiet",
      "--manifest-path",
      join(root, "Cargo.toml"),
      "--package",
      "xtask",
      "--",
      "gen-tokens",
      ...args,
    ],
    { cwd, encoding: "utf8" },
  );

const utilityProblems = async (source, entries) => {
  const built = (
    await compile(
      `${read("apps/desktop/node_modules/tailwindcss/theme.css")}\n${source}\n@tailwind utilities;`,
    )
  ).build(
    entries.map((c) => c.utility).concat(["bg-red-500", "p-5", "text-sm"]),
  );
  const problems = entries.flatMap((c) => [
    ...(source.replace(/\s+/gu, " ").includes(`${c.variable}: ${c.value};`)
      ? []
      : [`${c.name} variable/value`]),
    ...(built.includes(selector(c.utility)) ? [] : [`${c.name} utility`]),
  ]);
  for (const forbidden of ["bg-red-500", "p-5", "text-sm"])
    if (built.includes(selector(forbidden))) problems.push(forbidden);
  return problems;
};

test("Tailwind 4.3.5 compiles every token mapping and rejects defaults with per-element mutations", async () => {
  assert.equal(
    JSON.parse(read("apps/desktop/node_modules/tailwindcss/package.json"))
      .version,
    "4.3.5",
  );
  const source = read(cssPath);
  const tokens = JSON.parse(read(inputPath));
  const names = Object.values(tokens)
    .flatMap((g) => (g.tokens ?? []).map((t) => t.name))
    .concat(
      Object.keys(tokens.type.families),
      tokens.type.groups.flatMap((g) => g.styles.map((s) => s.name)),
    )
    .sort();
  assert.deepEqual(cases.map((c) => c.name).sort(), names);
  assert.deepEqual(await utilityProblems(source, cases), []);
  for (const entry of cases) {
    const changed = source
      .replace(/\s+/gu, " ")
      .replaceAll(`${entry.variable}: ${entry.value};`, "");
    assert.ok((await utilityProblems(changed, [entry])).length > 0, entry.name);
  }
  assert.ok(
    (
      await utilityProblems(source.replace("--*: initial;", ""), cases)
    ).includes("bg-red-500"),
  );
});

test("generation check rejects hand edits to either output and input without regeneration", () => {
  mkdirSync(join(root, "target"), { recursive: true });
  const scratch = mkdtempSync(join(root, "target", "ds-generation-"));
  try {
    symlinkSync(join(root, "node_modules"), join(scratch, "node_modules"));
    mkdirSync(dirname(join(scratch, inputPath)), { recursive: true });
    writeFileSync(join(scratch, inputPath), read(inputPath));
    const run = generator(scratch);
    assert.equal(run.status, 0, run.stderr);
    verifyIndependent(
      readFileSync(join(scratch, cssPath), "utf8"),
      JSON.parse(read(inputPath)),
    );
    assert.equal(generator(scratch, ["--check"]).status, 0);
    for (const path of [cssPath, tsPath]) {
      const original = readFileSync(join(scratch, path), "utf8");
      writeFileSync(join(scratch, path), original + "\n");
      assert.notEqual(generator(scratch, ["--check"]).status, 0, path);
      assert.equal(readFileSync(join(scratch, path), "utf8"), original + "\n");
      writeFileSync(join(scratch, path), original);
    }
    const changed = JSON.parse(read(inputPath));
    changed.spacing.tokens[0].value.light = "8px";
    writeFileSync(join(scratch, inputPath), JSON.stringify(changed));
    assert.notEqual(generator(scratch, ["--check"]).status, 0);
    writeFileSync(join(scratch, inputPath), "{}");
    assert.notEqual(generator(scratch).status, 0);
    assert.notEqual(generator(scratch, ["--unknown"]).status, 0);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});

test("removing a token name makes a typed consumer fail to compile", () => {
  const source = read(tsPath);
  const options = {
    strict: true,
    noEmit: true,
    skipLibCheck: true,
    target: ts.ScriptTarget.ESNext,
    module: ts.ModuleKind.ESNext,
  };
  const diagnose = (text) => {
    const host = ts.createCompilerHost(options);
    const name = join(root, "target", "token-types.ts");
    const original = host.getSourceFile;
    host.getSourceFile = (path, version, onError, fresh) =>
      path === name
        ? ts.createSourceFile(path, text, version, true)
        : original(path, version, onError, fresh);
    return ts
      .getPreEmitDiagnostics(ts.createProgram([name], options, host))
      .filter((d) => d.category === ts.DiagnosticCategory.Error);
  };
  const consumer =
    '\nconst selected: SpacingToken = "space-4";\nvoid selected;';
  assert.deepEqual(diagnose(source + consumer), []);
  assert.ok(
    diagnose(source.replace(/\s*\| "space-4"/u, "") + consumer).some(
      (d) => d.code === 2820 || d.code === 2322,
    ),
  );
});

test("CSS entry is confined to DS and Vite bundles the six protected fonts with OFL", () => {
  assert.equal(
    read("apps/desktop/src/shared/ds/theme.css"),
    '@import "tailwindcss" source(none);\n@import "./tokens.css";\n@import "flexlayout-react/style/light.css";\n@source "../../";\n@source not "./testing/overflow-geometry.ts";\n\n@layer base {\n  html {\n    font-family: var(--font-sans);\n  }\n}\n\n[data-dock-workspace] {\n  --flexlayout-font-family: var(--font-sans);\n  --flexlayout-font-size: var(--text-size-md);\n  --flexlayout-font-weight: var(--font-weight-medium);\n  --flexlayout-color-text: var(--color-ink);\n  --flexlayout-color-background: var(--color-surface);\n  --flexlayout-color-base: var(--color-surface);\n  --flexlayout-color-1: var(--color-bg);\n  --flexlayout-color-2: var(--color-surface-sunken);\n  --flexlayout-color-3: var(--color-line);\n  --flexlayout-color-4: var(--color-line);\n  --flexlayout-color-5: var(--color-line-strong);\n  --flexlayout-color-6: var(--color-line);\n  --flexlayout-color-icon: var(--color-ink-muted);\n  --flexlayout-color-overflow: var(--color-ink-muted);\n  --flexlayout-color-focus: var(--color-focus-ring);\n  --flexlayout-color-tab-selected: var(--color-primary);\n  --flexlayout-color-tab-selected-background: var(--color-primary-soft);\n  --flexlayout-color-tab-unselected: var(--color-ink-muted);\n  --flexlayout-color-drag1: var(--color-primary);\n  --flexlayout-color-drag2: var(--color-primary);\n  --flexlayout-color-drag1-background: var(--color-primary-soft);\n  --flexlayout-color-drag2-background: var(--color-primary-soft);\n  --flexlayout-color-drag-rect-border: var(--color-primary);\n  --flexlayout-color-drag-rect-background: var(--color-surface-raised);\n  --flexlayout-color-edge-icon: var(--color-primary);\n  --flexlayout-color-edge-marker: var(--color-line-strong);\n  --flexlayout-color-splitter: var(--color-line);\n  --flexlayout-color-splitter-hover: var(--color-line-strong);\n  --flexlayout-color-splitter-drag: var(--color-primary);\n  --flexlayout-color-splitter-handle: var(--color-line-strong);\n  --flexlayout-splitter-handle-visibility: visible;\n  --flexlayout-splitter-size: var(--border-width-hairline);\n  --flexlayout-splitter-active-size: var(--spacing-space-3);\n}\n\n[data-widget-gap="4"] [data-dock-workspace] {\n  --flexlayout-splitter-size: var(--spacing-space-1);\n}\n\n[data-widget-gap="8"] [data-dock-workspace] {\n  --flexlayout-splitter-size: var(--spacing-space-2);\n}\n\n[data-widget-gap="12"] [data-dock-workspace] {\n  --flexlayout-splitter-size: var(--spacing-space-3);\n}\n\n[data-widget-radius="4"] .flexlayout__tabset {\n  border-radius: var(--radius-sm);\n}\n\n[data-widget-radius="8"] .flexlayout__tabset {\n  border-radius: var(--radius-md);\n}\n\n[data-widget-radius="12"] .flexlayout__tabset {\n  border-radius: var(--radius-lg);\n}\n\n[data-dock-workspace] .flexlayout__float_window {\n  background: var(--color-surface);\n  box-shadow: var(--shadow-popover);\n}\n\n[data-dock-workspace] .flexlayout__float_window::after {\n  content: "";\n  position: absolute;\n  inset: 0;\n  z-index: var(--z-index-panel);\n  border: var(--border-width-hairline) solid var(--color-line-strong);\n  border-radius: inherit;\n  pointer-events: none;\n}\n\n[data-dock-workspace] .flexlayout__float_window_content {\n  margin: 0;\n}\n\n[data-dock-workspace] .flexlayout__float_window_drag_handle {\n  font-size: var(--spacing-icon-md);\n  opacity: 1;\n  --fl-color-icon: var(--color-ink);\n}\n\n[data-dock-workspace] .flexlayout__float_window_drag_handle + div > div {\n  opacity: 1 !important;\n}\n\n[data-dock-workspace] .flexlayout__float_window_drag_handle + div > div > div {\n  background-color: var(--color-ink-muted) !important;\n}\n\n[data-dock-workspace]\n  .flexlayout__float_window:not(\n    :has(\n      .flexlayout__tab_button ~ .flexlayout__tab_button,\n      .flexlayout__tabset ~ .flexlayout__tabset\n    )\n  )\n  .flexlayout__tab_toolbar_button-float {\n  display: none;\n}\n\n[data-dock-workspace] .flexlayout__splitter_drag {\n  outline: var(--border-width-hairline) solid var(--color-primary);\n}\n\n[data-dock-workspace] .flexlayout__splitter_drag .flexlayout__splitter_handle {\n  flex-shrink: 0;\n  background-color: var(--color-primary);\n}\n\n[data-dock-workspace]\n  .flexlayout__splitter_drag\n  .flexlayout__splitter_handle_horz {\n  width: var(--spacing-space-2);\n}\n\n[data-dock-workspace]\n  .flexlayout__splitter_drag\n  .flexlayout__splitter_handle_vert {\n  height: var(--spacing-space-2);\n}\n\n@keyframes spin {\n  to {\n    transform: rotate(360deg);\n  }\n}\n\n@keyframes fade-in {\n  from {\n    opacity: 0;\n  }\n}\n\n@utility markdown-bullets {\n  list-style-type: disc;\n}\n\n@utility markdown-bullets {\n  padding-inline-start: var(--spacing-space-6);\n}\n\n@utility markdown-ordered {\n  list-style-type: decimal;\n}\n\n@utility markdown-ordered {\n  padding-inline-start: var(--spacing-space-6);\n}\n\n@utility markdown-quote {\n  border-inline-start-width: var(--border-width-hairline);\n}\n\n@utility markdown-quote {\n  border-inline-start-style: solid;\n}\n\n@utility markdown-quote {\n  border-inline-start-color: var(--color-line-strong);\n}\n\n@utility markdown-quote {\n  padding-inline-start: var(--spacing-space-3);\n}\n\n@utility chat-input {\n  min-height: var(--spacing-chat-input-min);\n}\n\n@utility chat-input {\n  max-height: var(--spacing-chat-input-max);\n}\n\n@utility chat-input {\n  resize: none;\n}\n\n@utility markdown-content {\n  min-width: 0;\n}\n\n@utility markdown-content {\n  max-width: var(--spacing-prose-max);\n}\n\n@utility markdown-content {\n  overflow-wrap: anywhere;\n}\n\n@utility chat-content {\n  min-width: 0;\n}\n\n@utility chat-content {\n  white-space: pre-wrap;\n}\n\n@utility chat-content {\n  overflow-wrap: anywhere;\n}\n\n@utility markdown-link {\n  white-space: normal;\n}\n\n@utility markdown-link {\n  overflow-wrap: anywhere;\n}\n\n@utility markdown-link {\n  text-decoration-line: underline;\n}\n\n@utility status-sentence {\n  min-width: 0;\n}\n\n@utility status-sentence {\n  overflow-wrap: anywhere;\n}\n\n@utility dialog-overlay {\n  position: fixed;\n}\n\n@utility dialog-overlay {\n  inset: 0;\n}\n\n@utility skeleton-line {\n  height: var(--text-size-sm);\n}\n\n@utility border-b-hairline {\n  border-bottom-width: var(--border-width-hairline);\n}\n\n@utility transition-disclosure {\n  transition: transform var(--transition-duration-fast) var(--ease-out);\n}\n\n@utility rotate-disclosure {\n  transform: rotate(90deg);\n}\n\n@utility spin-indicator {\n  animation: spin calc(var(--transition-duration-flash) * 2) linear infinite;\n}\n\n@utility fade-in-indicator {\n  animation: fade-in var(--transition-duration-fast) var(--ease-out);\n}\n\n@utility w-switch {\n  width: calc(var(--spacing-icon-md) * 2);\n}\n\n@utility border-t-hairline {\n  border-top-width: var(--border-width-hairline);\n}\n\n@utility scroll-viewport-x {\n  position: relative;\n}\n\n@utility scroll-viewport-x {\n  overflow-x: auto !important;\n}\n\n@utility scroll-viewport-x {\n  overflow-y: hidden !important;\n}\n\n@utility scroll-viewport-y {\n  position: relative;\n}\n\n@utility scroll-viewport-y {\n  overflow-x: hidden !important;\n}\n\n@utility scroll-viewport-y {\n  overflow-y: auto !important;\n}\n\n@utility scroll-viewport-both {\n  position: relative;\n}\n\n@utility scroll-viewport-both {\n  overflow-x: auto !important;\n}\n\n@utility scroll-viewport-both {\n  overflow-y: auto !important;\n}\n\n@utility scroll-outline-inset {\n  outline-offset: calc(var(--border-width-focus) * -1);\n}\n\n@utility scroll-track-x {\n  height: var(--spacing-space-2);\n}\n\n@utility scroll-track-y {\n  width: var(--spacing-space-2);\n}\n\n@utility scroll-content-y {\n  min-width: 0 !important;\n}\n\n@utility scroll-content-y {\n  overflow-x: clip;\n}\n\n@utility scroll-flex {\n  min-height: 0;\n}\n\n@utility anchor-page-header {\n  anchor-name: --page-header;\n}\n\n@utility top-below-header {\n  top: var(--spacing-toolbar-height);\n}\n\n@utility top-below-header {\n  top: anchor(--page-header bottom, var(--spacing-toolbar-height));\n}\n\n@utility pointer-pass {\n  pointer-events: none;\n}\n\n@utility pointer-catch {\n  pointer-events: auto;\n}\n\n@utility scroll-flex {\n  min-width: 0;\n}\n\n@utility wrap-slot {\n  min-width: min(100%, var(--spacing-popover-min-width));\n}\n\n@utility stroke-icon {\n  stroke-width: var(--border-width-focus);\n}\n\n@utility stroke-linecap-round {\n  stroke-linecap: round;\n}\n\n@utility stroke-linejoin-round {\n  stroke-linejoin: round;\n}\n\n@utility bottom-border-hairline {\n  bottom: var(--border-width-hairline);\n}\n\n@utility h-border-hairline {\n  height: var(--border-width-hairline);\n}\n\n@utility left-border-hairline {\n  left: var(--border-width-hairline);\n}\n\n@utility ml-border-hairline {\n  margin-left: var(--border-width-hairline);\n}\n\n@utility size-border-hairline {\n  width: var(--border-width-hairline);\n}\n\n@utility size-border-hairline {\n  height: var(--border-width-hairline);\n}\n\n@utility top-border-hairline {\n  top: var(--border-width-hairline);\n}\n\n@utility w-border-focus {\n  width: var(--border-width-focus);\n}\n\n@utility w-border-hairline {\n  width: var(--border-width-hairline);\n}\n',
  );
  assert.match(
    read("apps/desktop/index.html"),
    /href="\/src\/shared\/ds\/theme\.css"/u,
  );
  assert.equal(read("apps/desktop/dist/OFL.txt"), read("design/fonts/OFL.txt"));
  const css = read(cssPath);
  for (const font of JSON.parse(read(inputPath)).type.fonts) {
    assert.ok(css.includes(`../../../../../design/${font.file}`));
  }
  assert.ok(!css.includes("https://"));
});
