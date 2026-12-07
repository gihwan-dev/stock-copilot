import { spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HOOKS_FILE, hooksText } from "../antigravity-hooks/config.mjs";
import {
  dumpJustfile,
  justfileProblems,
  readExpectedJustfile,
} from "../check-list/list.mjs";
import { installActionSpec, readTools } from "../ci/tools.mjs";
import {
  readPolicy as readWorkflowPolicy,
  repositoryFindings as workflowRepositoryFindings,
} from "../ci/workflow-policy/check.mjs";
import {
  HASHES_FILE,
  currentHashes,
  hashProblems,
} from "../claude-hooks/hashes.mjs";
import { gapTable, knownGaps } from "../known-gaps/list.mjs";
import {
  FRAGMENT_FILE,
  expectedFragment,
  renderJson,
} from "../sandbox/fragment.mjs";
import { localBuildEnv } from "./local-env.mjs";

export const KNOWN_GAPS_ADR_FILE = "docs/adr/0021-codex-compatible-harness.md";

const KNOWN_GAPS_LINE = /^known-gaps: .+$/gmu;

const repoRoot = resolve(fileURLToPath(import.meta.url), "..", "..", "..");

export const syncKnownGapsAdr = (root, { write = false } = {}) => {
  const summary = gapTable(knownGaps(root)).split("\n").at(-1);
  const adrPath = join(root, KNOWN_GAPS_ADR_FILE);
  const original = readFileSync(adrPath, "utf8");
  const matches = [...original.matchAll(KNOWN_GAPS_LINE)];
  if (matches.length !== 1) {
    return {
      step: "known-gaps-adr",
      ok: false,
      updated: false,
      detail: `${KNOWN_GAPS_ADR_FILE}에 known-gaps: 요약 줄이 정확히 1개여야 한다 (발견: ${matches.length}개)`,
    };
  }
  const current = matches[0][0];
  if (current === summary) {
    return {
      step: "known-gaps-adr",
      ok: true,
      updated: false,
      detail: summary,
    };
  }
  if (!write) {
    return {
      step: "known-gaps-adr",
      ok: false,
      updated: false,
      detail: `${KNOWN_GAPS_ADR_FILE} 불일치: 현재 "${current}", 실측 "${summary}"`,
    };
  }
  const next = original.replace(KNOWN_GAPS_LINE, summary);
  writeFileSync(adrPath, next, "utf8");
  return {
    step: "known-gaps-adr",
    ok: true,
    updated: true,
    detail: summary,
  };
};

const CODEX_TARGETS = [
  ".codex/config.toml",
  "harness/codex-hooks/policy-coverage.json",
  ".codex/hooks.json",
];

const snapshotFiles = (root, paths) =>
  paths.map((path) => {
    try {
      return readFileSync(join(root, path), "utf8");
    } catch {
      return undefined;
    }
  });

const syncCodexConfig = (root, { write = false, env = process.env } = {}) => {
  const before = write ? snapshotFiles(root, CODEX_TARGETS) : undefined;
  const script = join(root, "harness/codex-hooks/config.mjs");
  const args = write ? [script, "--write"] : [script];
  const run = spawnSync(process.execPath, args, {
    cwd: root,
    encoding: "utf8",
    env: localBuildEnv(env),
  });
  const after = write ? snapshotFiles(root, CODEX_TARGETS) : undefined;
  const changed =
    write &&
    run.status === 0 &&
    before.some((content, index) => content !== after[index]);
  const detail = (run.stderr || run.stdout || "").trim();
  return {
    step: "codex-config",
    ok: run.status === 0,
    updated: changed,
    detail: detail === "" ? "ok" : detail,
  };
};

const syncAntigravityConfig = (root, { write = false } = {}) => {
  const target = join(root, HOOKS_FILE);
  const expected = hooksText();
  let actual;
  try {
    actual = readFileSync(target, "utf8");
  } catch {
    actual = undefined;
  }
  if (actual === expected) {
    return {
      step: "antigravity-config",
      ok: true,
      updated: false,
      detail: HOOKS_FILE,
    };
  }
  if (!write) {
    return {
      step: "antigravity-config",
      ok: false,
      updated: false,
      detail: `${HOOKS_FILE}: node harness/antigravity-hooks/config.mjs --write로 다시 생성하라`,
    };
  }
  mkdirSync(dirname(target), { recursive: true });
  writeFileSync(target, expected, "utf8");
  return {
    step: "antigravity-config",
    ok: true,
    updated: true,
    detail: HOOKS_FILE,
  };
};

const syncSandboxFragment = (root, { write = false } = {}) => {
  const target = join(root, FRAGMENT_FILE);
  const expected = renderJson(expectedFragment(root));
  let actual;
  try {
    actual = readFileSync(target, "utf8");
  } catch {
    actual = undefined;
  }
  if (actual === expected) {
    return {
      step: "sandbox-fragment",
      ok: true,
      updated: false,
      detail: FRAGMENT_FILE,
    };
  }
  if (!write) {
    return {
      step: "sandbox-fragment",
      ok: false,
      updated: false,
      detail: `${FRAGMENT_FILE}: node harness/sandbox/fragment.mjs --write로 다시 생성하라`,
    };
  }
  writeFileSync(target, expected, "utf8");
  return {
    step: "sandbox-fragment",
    ok: true,
    updated: true,
    detail: FRAGMENT_FILE,
  };
};

const checkJustfileMatch = (root) => {
  const dump = dumpJustfile(join(root, "justfile"));
  const expected = readExpectedJustfile(root);
  const problems = justfileProblems(dump, expected);
  return {
    step: "justfile-check",
    ok: problems.length === 0,
    updated: false,
    detail: problems.length === 0 ? "ok" : problems.join("; "),
  };
};

const checkWorkflowPolicy = (root) => {
  const findings = workflowRepositoryFindings(
    root,
    readWorkflowPolicy(root),
    installActionSpec(readTools(root)),
  );
  return {
    step: "workflow-policy",
    ok: findings.length === 0,
    updated: false,
    detail:
      findings.length === 0
        ? "ok"
        : findings.map((item) => `${item.path}: ${item.rule}`).join("; "),
  };
};

const syncClaudeHashes = (root, { write = false } = {}) => {
  const target = join(root, HASHES_FILE);
  const computed = currentHashes(root);
  const expectedText = `${JSON.stringify(computed, undefined, 2)}\n`;
  let existingText;
  try {
    existingText = readFileSync(target, "utf8");
  } catch {
    existingText = undefined;
  }
  let updated = false;
  if (write && existingText !== expectedText) {
    writeFileSync(target, expectedText, "utf8");
    updated = true;
  }
  let stored;
  try {
    stored = JSON.parse(readFileSync(target, "utf8"));
  } catch {
    return {
      step: "claude-hooks-hashes",
      ok: false,
      updated,
      detail: `${HASHES_FILE}을 읽지 못했다`,
    };
  }
  const problems = hashProblems(root, stored);
  return {
    step: "claude-hooks-hashes",
    ok: problems.length === 0,
    updated,
    detail: problems.length === 0 ? "ok" : problems.join("; "),
  };
};

export const syncProtected = (
  root = repoRoot,
  { write = false, env = process.env, runners = {} } = {},
) => {
  const envWithJobs = localBuildEnv(env);
  const priorResults = [
    (runners.codexConfig ?? syncCodexConfig)(root, { write, env: envWithJobs }),
    (runners.antigravityConfig ?? syncAntigravityConfig)(root, { write }),
    (runners.sandboxFragment ?? syncSandboxFragment)(root, { write }),
    (runners.knownGapsAdr ?? syncKnownGapsAdr)(root, { write }),
    (runners.justfileCheck ?? checkJustfileMatch)(root),
    (runners.workflowPolicy ?? checkWorkflowPolicy)(root),
  ];
  const priorFailed = priorResults.some((entry) => !entry.ok);
  const hashResult =
    write && priorFailed
      ? {
          step: "claude-hooks-hashes",
          ok: false,
          updated: false,
          skippedWrite: true,
          detail: "선행 단계 실패로 hashes.json 쓰기를 중단했다",
        }
      : (runners.claudeHashes ?? syncClaudeHashes)(root, { write });
  const results = [...priorResults, hashResult];
  const failures = results.filter((entry) => !entry.ok);
  return {
    root,
    mode: write ? "write" : "check",
    cargoBuildJobs: envWithJobs.CARGO_BUILD_JOBS ?? null,
    ok: failures.length === 0,
    failureCount: failures.length,
    results,
  };
};

const formatText = (report) =>
  [
    ...report.results.map(
      (entry) =>
        `${entry.ok ? "PASS" : "FAIL"} ${entry.step}${entry.updated ? " (updated)" : ""}: ${entry.detail}`,
    ),
    `sync-protected (${report.mode}): ${report.failureCount} failure(s)${report.cargoBuildJobs !== null ? ` [CARGO_BUILD_JOBS=${report.cargoBuildJobs}]` : ""}`,
  ].join("\n");

const parseArgs = (argv) => {
  let write = false;
  let format = "text";
  let root = repoRoot;
  for (let index = 0; index < argv.length; index += 1) {
    const token = argv[index];
    if (token === "--write") {
      write = true;
    } else if (token === "--check") {
      write = false;
    } else if (token === "--format") {
      format = argv[index + 1] ?? "";
      index += 1;
    } else if (token.startsWith("--format=")) {
      format = token.slice("--format=".length);
    } else if (token === "--root") {
      root = resolve(argv[index + 1] ?? "");
      index += 1;
    } else if (token.startsWith("--root=")) {
      root = resolve(token.slice("--root=".length));
    } else if (token === "--help") {
      return { help: true };
    } else {
      return { error: `알 수 없는 인자: ${token}` };
    }
  }
  if (!["text", "json"].includes(format)) {
    return { error: `알 수 없는 출력 형식: ${format} (허용: text, json)` };
  }
  return { write, format, root };
};

const USAGE =
  "사용법: node harness/workflow/sync-protected.mjs [--check|--write] [--root <경로>] [--format text|json]\n";

export const runCli = (argv, { env = process.env, runners } = {}) => {
  const parsed = parseArgs(argv);
  if (parsed.help === true) {
    return { status: 0, stdout: USAGE, stderr: "" };
  }
  if (parsed.error !== undefined) {
    return { status: 2, stdout: "", stderr: `${parsed.error}\n${USAGE}` };
  }
  try {
    const report = syncProtected(parsed.root, {
      write: parsed.write,
      env,
      runners,
    });
    const stdout =
      parsed.format === "json"
        ? `${JSON.stringify(report, undefined, 2)}\n`
        : `${formatText(report)}\n`;
    return { status: report.ok ? 0 : 1, stdout, stderr: "" };
  } catch (error) {
    return {
      status: 1,
      stdout: "",
      stderr: `${error instanceof Error ? error.message : String(error)}\n`,
    };
  }
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const result = runCli(process.argv.slice(2));
  if (result.stdout !== "") process.stdout.write(result.stdout);
  if (result.stderr !== "") process.stderr.write(result.stderr);
  process.exitCode = result.status;
}
