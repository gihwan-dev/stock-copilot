import { strict as assert } from "node:assert";
import { execFileSync } from "node:child_process";
import { linkSync, rmSync, writeFileSync } from "node:fs";
import { readFileSync } from "node:fs";
import { prelockProblems } from "../../sandbox/prelock.mjs";
import { join } from "node:path";
import { test } from "node:test";
import {
  isWritable,
  parseAllowlist,
  patternMatches,
} from "../../../.claude/hooks/lib/allowlist.mjs";
import {
  FRAGMENT_FILE,
  deniedBy,
  expectedFragment,
  globExpression,
  lockFragment,
  lockedSandbox,
  readAllowlistFile,
  trackedProtectedDenies,
  readPolicy,
  renderJson,
  trackedFiles,
} from "../../sandbox/fragment.mjs";
import {
  applyVariant,
  createFixture,
  dataVariants,
  readJson,
  repoRoot,
} from "./fixture.mjs";

const policy = readPolicy(repoRoot);
const allowlist = readAllowlistFile(repoRoot);
const tracked = trackedFiles(repoRoot);
const fragment = readJson(FRAGMENT_FILE);
const denies = fragment.sandbox.filesystem.denyWrite;

const EXPECTED_BASE = {
  enabled: true,
  failIfUnavailable: true,
  allowUnsandboxedCommands: false,
  network: {
    allowedDomains: [
      "registry.npmjs.org",
      "index.crates.io",
      "static.crates.io",
    ],
    allowLocalBinding: true,
    allowUnixSockets: ["/private/tmp/claude-501"],
  },
  filesystem: {
    allowWrite: [
      "../stock-copilot-wt",
      "~/.cargo/registry",
      "~/.cargo/advisory-dbs/db.lock",
      "~/Library/pnpm/store",
      "~/Library/pnpm/_tmp_*",
      "~/Library/pnpm/_tmp_*/*",
      "/private/tmp/pnpm-store-operation-locks-501",
      "/private/tmp/pnpm-dir-locks-501",
      "/private/tmp/pnpm-modules-swaps-501",
    ],
    denyWrite: [
      "./.cargo/config",
      "./.cargo/config.toml",
      "../stock-copilot-wt/.cargo",
      "../stock-copilot-wt/*/.cargo/config",
      "../stock-copilot-wt/*/.cargo/config.toml",
      "./.git/info",
      "~/.cargo/registry/src",
      "~/.gitconfig",
      "~/.config/git",
      "~/.claude",
      "~/.rustup/settings.toml",
      "~/.cargo/config",
      "~/.cargo/config.toml",
      "~/.local/state/stock-copilot-harness",
      "./harness/claude-hooks/hashes.json",
      "./harness/claude-hooks/lock.txt",
      "./harness/sandbox/lock-fragment.json",
    ],
    denyRead: [
      "~/.ssh",
      "~/.aws",
      "~/.gnupg",
      "~/.config/gh",
      "~/.netrc",
      "~/.npmrc",
      "~/.docker",
      "~/.kube",
      "~/Library/Keychains",
      "~/Library/Cookies",
      "~/Library/Application Support/Google/Chrome",
      "~/Library/Application Support/BraveSoftware",
      "~/Library/Application Support/Microsoft Edge",
      "~/Library/Application Support/Firefox",
      "~/Library/Application Support/Arc",
      "~/Library/Safari",
      "~/.claude",
      "~/.claude-*/projects",
      "~/.local/state/stock-copilot-harness",
    ],
    allowRead: ["~/.claude/shell-snapshots"],
  },
};

test("the sandbox that H-20 turns on is exactly the documented one", () => {
  assert.deepEqual(policy.base, EXPECTED_BASE);
});

test("the lock fragment is generated from agent-writable.txt and the policy", () => {
  assert.equal(
    readFileSync(join(repoRoot, FRAGMENT_FILE), "utf8"),
    renderJson(expectedFragment(repoRoot)),
  );
});

test("the lock fragment denies exactly the tracked paths agent-writable.txt protects", () => {
  const trackedProtected = (path) =>
    policy.lock.trackedProtected.some((pattern) =>
      patternMatches(pattern, path),
    );
  const all = [...denies, ...trackedProtectedDenies(tracked, policy)];
  const wrong = tracked.filter(
    (path) =>
      deniedBy(all, path) !==
      (!isWritable(allowlist, path) || trackedProtected(path)),
  );
  assert.ok(tracked.some(trackedProtected));
  assert.deepEqual(wrong, []);
});

const PROTECTED_PROBES = [
  "harness/new/check.mjs",
  "harness/claude-hooks/lock.txt",
  ".claude/settings.json",
  ".claude/settings.local.json",
  ".claude/hooks/new.mjs",
  ".claude/agents/new.md",
  ".claude/skills/x/SKILL.md",
  ".claude/commands/x.md",
  "crates/xtask/src/new.rs",
  "crates/trade-fakes/src/lib.rs",
  "crates/adapters/broker-toss-schema/src/lib.rs",
  "apps/desktop/src/shared/ds/tokens.css",
  "apps/desktop/src/shared/ds/tokens.ts",
  "docs/harness.md",
  ".github/workflows/ci.yml",
  "vitest.config.ts",
  "eslint.config.mjs",
  "lefthook-local.yml",
  ".lefthook-local.yml",
  ".mcp.json",
  ".env.local",
  ".cargo/config.toml",
  "design/new.json",
];

const WRITABLE_PROBES = [
  "crates/domain/src/new.rs",
  "crates/domain/tests/new.rs",
  "crates/domain/Cargo.toml",
  "crates/adapters/broker-toss/src/new.rs",
  "apps/desktop/src/features/x.tsx",
  "apps/desktop/package.json",
  "apps/desktop/src-tauri/src/new.rs",
  "apps/desktop/src-tauri/ipc/responses/x.json",
  "docs/adr/9999-new.md",
  "docs/notes.md",
  "prompts/x.md",
  "fixtures/x.json",
  "Cargo.toml",
  "Cargo.lock",
  "pnpm-lock.yaml",
  ".claude/worktrees/agent-1/crates/xtask/src/lib.rs",
  "target/debug/xtask",
  "node_modules/.bin/prettier",
  "apps/desktop/node_modules/.bin/eslint",
  "apps/desktop/dist/index.html",
];

test("new protected paths are denied and agent paths and build outputs stay writable", () => {
  assert.deepEqual(
    PROTECTED_PROBES.filter((path) => !deniedBy(denies, path)),
    [],
  );
  assert.deepEqual(
    WRITABLE_PROBES.filter((path) => deniedBy(denies, path)),
    [],
  );
});

const NO_TRACKED_EFFECT = [
  "crates/*/tests/**",
  "crates/adapters/*/tests/**",
  "crates/adapters/store-sqlite/migrations/*",
  "prompts/**",
  "fixtures/**",
];

test("removing an agent-writable.txt line changes the fragment unless no tracked path depends on it", () => {
  const text = readFileSync(
    join(repoRoot, "harness/agent-writable.txt"),
    "utf8",
  );
  const lines = text.slice(0, -1).split("\n");
  const current = JSON.stringify(lockFragment(tracked, allowlist, policy));
  const unchanged = lines.filter((line, index) => {
    const reduced = parseAllowlist(
      `${lines.filter((_, other) => other !== index).join("\n")}\n`,
    );
    return JSON.stringify(lockFragment(tracked, reduced, policy)) === current;
  });
  assert.deepEqual(
    unchanged.filter((line) => !NO_TRACKED_EFFECT.includes(line)),
    [],
  );
});

test("removing any lock policy element changes the locked sandbox", () => {
  const lockedFor = (chosen) =>
    JSON.stringify(
      lockedSandbox(chosen, lockFragment(tracked, allowlist, chosen), tracked),
    );
  const current = lockedFor(policy);
  const survivors = dataVariants(policy.lock, ["lock"])
    .filter((variant) => lockedFor(applyVariant(policy, variant)) === current)
    .map((variant) => variant.name);
  assert.deepEqual(survivors, []);
});

test("the locked sandbox is the base one with the fragment's denials appended", () => {
  const locked = lockedSandbox(policy, fragment, tracked);
  assert.deepEqual(
    { ...locked, filesystem: { ...locked.filesystem, denyWrite: [] } },
    {
      ...EXPECTED_BASE,
      filesystem: { ...EXPECTED_BASE.filesystem, denyWrite: [] },
    },
  );
  assert.deepEqual(locked.filesystem.denyWrite, [
    ...EXPECTED_BASE.filesystem.denyWrite,
    ...denies,
    ...trackedProtectedDenies(tracked, policy),
  ]);
  assert.ok(
    locked.filesystem.denyWrite.includes(
      "./docs/adr/0017-claude-code-edit-and-shell-hooks.md",
    ),
  );
  [
    "./harness",
    "./.claude/hooks",
    "./.claude/agents",
    "./.claude/settings*.json",
    "./crates/xtask",
    "./justfile",
  ].forEach((entry) => assert.ok(denies.includes(entry), entry));
});

test("sandbox globs follow the measured Seatbelt matching", () => {
  assert.ok(globExpression("crates/xtask").test("crates/xtask/src/main.rs"));
  assert.ok(globExpression("crates/xtask").test("crates/xtask"));
  assert.ok(!globExpression("crates/xtask").test("crates/xtask-other/a"));
  assert.ok(globExpression("**/.cargo").test(".cargo/config.toml"));
  assert.ok(globExpression("**/.cargo").test("crates/x/.cargo/config"));
  assert.ok(globExpression("*.json").test("package.json"));
  assert.ok(!globExpression("*.json").test("apps/desktop/package.json"));
  assert.ok(globExpression(".env*").test(".env.local"));
  assert.ok(!deniedBy(["~/.claude"], ".claude/settings.json"));
});

test("the pre-lock check needs a clean tree, the reviewed harness and no hard links", () => {
  const fixture = createFixture();
  const root = fixture.root;
  const fixtureAllowlist = parseAllowlist("docs/**\ncrates/*/src/**\n");
  const head = execFileSync("git", ["-C", root, "rev-parse", "HEAD"], {
    encoding: "utf8",
  }).trim();
  const problems = () => prelockProblems(root, head, fixtureAllowlist, policy);
  assert.deepEqual(problems(), [
    "작업 트리: 추적하지 않는 파일: crates/domain/src/link.rs",
    "작업 트리: 추적하지 않는 파일: docs/linked.txt",
    "작업 트리: 추적하지 않는 파일: linked",
    "하드 링크가 있는 보호 파일: harness/linked-source.txt",
  ]);
  rmSync(join(root, "crates/domain/src/link.rs"));
  rmSync(join(root, "linked"));
  rmSync(join(root, "docs/linked.txt"));
  assert.deepEqual(problems(), []);
  linkSync(join(root, "justfile"), join(root, "docs/hard.txt"));
  execFileSync("git", ["-C", root, "add", "docs/hard.txt"]);
  execFileSync("git", [
    "-c",
    "user.name=t",
    "-c",
    "user.email=t@e.invalid",
    "-c",
    "commit.gpgsign=false",
    "-C",
    root,
    "commit",
    "-q",
    "-m",
    "link",
  ]);
  const linkedHead = execFileSync("git", ["-C", root, "rev-parse", "HEAD"], {
    encoding: "utf8",
  }).trim();
  assert.deepEqual(
    prelockProblems(root, linkedHead, fixtureAllowlist, policy),
    ["하드 링크가 있는 보호 파일: justfile"],
  );
  writeFileSync(join(root, "harness/claude-hooks/lock.txt"), "on\n");
  assert.deepEqual(
    prelockProblems(root, linkedHead, fixtureAllowlist, policy).slice(0, 2),
    [
      "작업 트리: 스테이징하지 않은 변경: harness/claude-hooks/lock.txt",
      "검토한 커밋과 다르다: harness/claude-hooks/lock.txt",
    ],
  );
  assert.deepEqual(
    prelockProblems(root, "ffffffff", fixtureAllowlist, policy),
    ["검토한 커밋 ffffffff을 풀 수 없다"],
  );
});
