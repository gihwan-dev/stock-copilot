import { strict as assert } from "node:assert";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../test-temp.mjs";
import {
  DEFAULT_LOCAL_CARGO_BUILD_JOBS,
  cargoEnvPrefix,
  isCiEnvironment,
  localBuildEnv,
} from "../../workflow/local-env.mjs";
import {
  KNOWN_GAPS_ADR_FILE,
  runCli,
  syncKnownGapsAdr,
  syncProtected,
} from "../../workflow/sync-protected.mjs";

const makeKnownGapsFixture = (adrSummaryLine) => {
  const root = mkdtempSync(join(tmpdir(), "sync-protected-"));
  mkdirSync(join(root, "harness/claude-hooks"), { recursive: true });
  mkdirSync(join(root, "harness/eslint-violations"), { recursive: true });
  mkdirSync(join(root, "docs/adr"), { recursive: true });
  for (const name of [
    "bash-cases.json",
    "edit-cases.json",
    "agent-cases.json",
  ]) {
    writeFileSync(join(root, "harness/claude-hooks", name), "[]\n");
  }
  writeFileSync(
    join(root, "harness/eslint-violations/cases.json"),
    JSON.stringify({
      cases: {
        "sample.ts": { row: "sample", expect: "KNOWN_GAP", reports: [] },
      },
    }),
  );
  writeFileSync(
    join(root, KNOWN_GAPS_ADR_FILE),
    [
      "# ADR 0021",
      "",
      "## 알려진 빈틈",
      "",
      "- 항목 하나",
      "",
      adrSummaryLine,
      "",
    ].join("\n"),
  );
  return root;
};

test("localBuildEnv applies CARGO_BUILD_JOBS=4 outside CI and leaves CI unchanged", () => {
  assert.equal(isCiEnvironment({}), false);
  assert.equal(isCiEnvironment({ CI: "true" }), true);
  assert.equal(isCiEnvironment({ GITHUB_ACTIONS: "true" }), true);

  assert.equal(
    localBuildEnv({}).CARGO_BUILD_JOBS,
    DEFAULT_LOCAL_CARGO_BUILD_JOBS,
  );
  assert.equal(localBuildEnv({ CARGO_BUILD_JOBS: "2" }).CARGO_BUILD_JOBS, "2");
  assert.equal(localBuildEnv({ CI: "true" }).CARGO_BUILD_JOBS, undefined);
  assert.equal(cargoEnvPrefix({}), "CARGO_BUILD_JOBS=4 ");
  assert.equal(cargoEnvPrefix({ GITHUB_ACTIONS: "true" }), "");
});

test("syncKnownGapsAdr detects drift, updates on write, and fails closed on missing or duplicate lines", () => {
  const root = makeKnownGapsFixture(
    "known-gaps: 999건 (eslint 0건, hook 0건, adr 999건(문서만(예제 없음)))",
  );
  try {
    const checkDrift = syncKnownGapsAdr(root, { write: false });
    assert.equal(checkDrift.ok, false);
    assert.equal(checkDrift.updated, false);
    assert.match(checkDrift.detail, /불일치/u);

    const written = syncKnownGapsAdr(root, { write: true });
    assert.equal(written.ok, true);
    assert.equal(written.updated, true);
    assert.equal(
      written.detail,
      "known-gaps: 2건 (eslint 1건, hook 0건, adr 1건(문서만(예제 없음)))",
    );

    const checkAfter = syncKnownGapsAdr(root, { write: false });
    assert.equal(checkAfter.ok, true);
    assert.equal(checkAfter.updated, false);
    assert.ok(
      readFileSync(join(root, KNOWN_GAPS_ADR_FILE), "utf8").includes(
        written.detail,
      ),
    );

    writeFileSync(join(root, KNOWN_GAPS_ADR_FILE), "# ADR 0021\nno summary\n");
    const missing = syncKnownGapsAdr(root, { write: true });
    assert.equal(missing.ok, false);
    assert.match(missing.detail, /발견: 0개/u);

    writeFileSync(
      join(root, KNOWN_GAPS_ADR_FILE),
      "known-gaps: 1건\nknown-gaps: 2건\n",
    );
    const duplicate = syncKnownGapsAdr(root, { write: true });
    assert.equal(duplicate.ok, false);
    assert.match(duplicate.detail, /발견: 2개/u);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("syncProtected runs steps in canonical order with claude-hooks-hashes last", () => {
  const order = [];
  const passStep = (name) => () => {
    order.push(name);
    return { step: name, ok: true, updated: false, detail: "ok" };
  };
  const report = syncProtected("/tmp/fake-root", {
    write: false,
    env: {},
    runners: {
      codexConfig: passStep("codex-config"),
      antigravityConfig: passStep("antigravity-config"),
      sandboxFragment: passStep("sandbox-fragment"),
      knownGapsAdr: passStep("known-gaps-adr"),
      justfileCheck: passStep("justfile-check"),
      workflowPolicy: passStep("workflow-policy"),
      claudeHashes: passStep("claude-hooks-hashes"),
    },
  });
  assert.equal(report.ok, true);
  assert.equal(report.cargoBuildJobs, "4");
  assert.deepEqual(order, [
    "codex-config",
    "antigravity-config",
    "sandbox-fragment",
    "known-gaps-adr",
    "justfile-check",
    "workflow-policy",
    "claude-hooks-hashes",
  ]);
});

test("CLI supports --format json, --help, and returns non-zero when any step fails", () => {
  const help = runCli(["--help"]);
  assert.equal(help.status, 0);
  assert.match(help.stdout, /sync-protected\.mjs/u);

  const failing = runCli(["--check", "--format", "json"], {
    env: {},
    runners: {
      codexConfig: () => ({
        step: "codex-config",
        ok: true,
        updated: false,
        detail: "ok",
      }),
      antigravityConfig: () => ({
        step: "antigravity-config",
        ok: true,
        updated: false,
        detail: "ok",
      }),
      sandboxFragment: () => ({
        step: "sandbox-fragment",
        ok: true,
        updated: false,
        detail: "ok",
      }),
      knownGapsAdr: () => ({
        step: "known-gaps-adr",
        ok: false,
        updated: false,
        detail: "drift",
      }),
      justfileCheck: () => ({
        step: "justfile-check",
        ok: true,
        updated: false,
        detail: "ok",
      }),
      workflowPolicy: () => ({
        step: "workflow-policy",
        ok: true,
        updated: false,
        detail: "ok",
      }),
      claudeHashes: () => ({
        step: "claude-hooks-hashes",
        ok: true,
        updated: false,
        detail: "ok",
      }),
    },
  });
  assert.equal(failing.status, 1);
  const parsed = JSON.parse(failing.stdout);
  assert.equal(parsed.ok, false);
  assert.equal(parsed.failureCount, 1);
});

test("syncProtected in --write mode aborts claude-hooks-hashes write when any earlier step fails", () => {
  let hashWriteCalled = false;
  const passStep = (name) => () => ({
    step: name,
    ok: true,
    updated: false,
    detail: "ok",
  });
  const writeReport = syncProtected("/tmp/fake-root", {
    write: true,
    env: {},
    runners: {
      codexConfig: () => ({
        step: "codex-config",
        ok: false,
        updated: false,
        detail: "codex config failed",
      }),
      antigravityConfig: passStep("antigravity-config"),
      sandboxFragment: passStep("sandbox-fragment"),
      knownGapsAdr: passStep("known-gaps-adr"),
      justfileCheck: passStep("justfile-check"),
      workflowPolicy: passStep("workflow-policy"),
      claudeHashes: () => {
        hashWriteCalled = true;
        return {
          step: "claude-hooks-hashes",
          ok: true,
          updated: true,
          detail: "ok",
        };
      },
    },
  });
  assert.equal(hashWriteCalled, false);
  assert.equal(writeReport.ok, false);
  const hashEntry = writeReport.results.at(-1);
  assert.equal(hashEntry.step, "claude-hooks-hashes");
  assert.equal(hashEntry.ok, false);
  assert.equal(hashEntry.updated, false);
  assert.equal(hashEntry.skippedWrite, true);
  assert.match(
    hashEntry.detail,
    /선행 단계 실패로 hashes\.json 쓰기를 중단했다/u,
  );

  let hashCheckCalled = false;
  const checkReport = syncProtected("/tmp/fake-root", {
    write: false,
    env: {},
    runners: {
      codexConfig: () => ({
        step: "codex-config",
        ok: false,
        updated: false,
        detail: "drift",
      }),
      antigravityConfig: passStep("antigravity-config"),
      sandboxFragment: passStep("sandbox-fragment"),
      knownGapsAdr: passStep("known-gaps-adr"),
      justfileCheck: passStep("justfile-check"),
      workflowPolicy: passStep("workflow-policy"),
      claudeHashes: () => {
        hashCheckCalled = true;
        return {
          step: "claude-hooks-hashes",
          ok: true,
          updated: false,
          detail: "ok",
        };
      },
    },
  });
  assert.equal(hashCheckCalled, true);
  assert.equal(checkReport.ok, false);
});
