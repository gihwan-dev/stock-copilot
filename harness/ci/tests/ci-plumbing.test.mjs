import { strict as assert } from "node:assert";
import {
  LINUX_PARTS,
  LINUX_TEST_JOBS,
  LINUX_XTASK_JOBS,
} from "../split-jobs.mjs";
import { spawnSync } from "node:child_process";
import {
  existsSync,
  lstatSync,
  mkdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import {
  MAX_ACTIVE_HASHES_PER_CRATE,
  STALE_ARTIFACT_WINDOW_MS,
  pruneStaleWorkspaceDeps,
  readWorkspaceTargetPrefixes,
} from "../build-cache.mjs";
import {
  DIST_DIR,
  STAMP_FILE,
  buildDist,
  syncDirectoryPreserveMtime,
} from "../build-dist.mjs";
import { mkdtempSync } from "../managed-temp.mjs";
import { ZERO, changedRecently, rangeFor } from "../ci-range.mjs";
import { existingIssue, issueBody } from "../notify.mjs";
import {
  cargoArgs,
  exclusionProblems,
  nextestFilter,
  readExclusions,
  readMetadata,
} from "../linux/exclusions.mjs";
import { INNER_SCRIPT, offlineCommand } from "../linux/offline.mjs";
import { VERIFIER, parseArguments } from "../signatures/from-base.mjs";
import {
  fetchedOwnerKeys,
  ownerKeysFromResponse,
  ownerKeysRequest,
  ownerKeysUrl,
} from "../signatures/owner-keys.mjs";
import {
  fetchCargo,
  fetchMacos,
  installActionSpec,
  lefthookAsset,
  prefetchDependencies,
  prefetchManifest,
  readTools,
} from "../tools.mjs";
import {
  childEnvironment,
  commit,
  createRepository,
  gitIn,
  removeRepository,
  repoRoot,
  run,
  runBaseStep,
  scratch,
  workflowRun,
  write,
} from "./signature-repo.mjs";

const VERIFIER_FILES = [
  "harness/ci/signatures/verify.mjs",
  "harness/ci/managed-temp.mjs",
  "harness/ci/signatures/manifests.mjs",
  "harness/ci/signatures/owner-keys.mjs",
  "harness/ci/signatures/owner.txt",
  "harness/claude-hooks/rules.json",
  "harness/ci/signatures/lock-point.txt",
  ".claude/hooks/lib/allowlist.mjs",
  "harness/agent-writable.txt",
  "harness/allowed_signers",
];

const workflow = (name) =>
  JSON.parse(
    readFileSync(join(repoRoot, ".github", "workflows", name), "utf8"),
  );

const runs = (job) => job.steps.map((step) => step.run ?? step.uses);

test("the Linux exclusion list holds exactly the reviewed macOS-only crates and tests", () => {
  const exclusions = readExclusions(repoRoot);
  assert.deepEqual(
    exclusions.crates.map((entry) => entry.name),
    [
      "src-tauri",
      "e2e-app",
      "platform-macos",
      "secrets-keychain",
      "store-sqlite",
    ],
  );
  assert.deepEqual(
    exclusions.tests.map((entry) => `${entry.package}::${entry.module}`),
    ["xtask::network_sandbox_tests", "xtask::nested_sandbox_tests"],
  );
  assert.deepEqual(
    exclusionProblems(repoRoot, exclusions, readMetadata(repoRoot)),
    [],
  );
  assert.deepEqual(cargoArgs(exclusions), [
    "--exclude",
    "src-tauri",
    "--exclude",
    "e2e-app",
    "--exclude",
    "platform-macos",
    "--exclude",
    "secrets-keychain",
    "--exclude",
    "store-sqlite",
  ]);
  assert.equal(
    nextestFilter(exclusions),
    "not ((package(xtask) & (test(/^network_sandbox_tests::/) | test(/^nested_sandbox_tests::/))))",
  );
});

test("a stale or open exclusion list fails its verification", () => {
  const exclusions = readExclusions(repoRoot);
  const metadata = readMetadata(repoRoot);
  const withDependent = {
    ...metadata,
    packages: metadata.packages.map((member) =>
      member.name === "domain"
        ? {
            ...member,
            dependencies: [...member.dependencies, { name: "platform-macos" }],
          }
        : member,
    ),
  };
  assert.deepEqual(exclusionProblems(repoRoot, exclusions, withDependent), [
    "domain: 제외된 platform-macos에 의존하므로 함께 제외해야 한다",
  ]);
  assert.deepEqual(
    exclusionProblems(
      repoRoot,
      {
        crates: [
          ...exclusions.crates,
          { name: "ghost", reason: "없음" },
          exclusions.crates[0],
        ],
        tests: [
          ...exclusions.tests,
          { package: "xtask", module: "ghost_tests", reason: "없음" },
          { package: "src-tauri", module: "x", reason: "없음" },
        ],
      },
      metadata,
    ),
    [
      "src-tauri: 두 번 있다",
      "ghost: 작업 공간 crate가 아니다",
      "xtask::ghost_tests: 그런 모듈 선언이 없다",
      "src-tauri: crate 전체가 제외되어 테스트 제외가 필요 없다",
    ],
  );
  assert.equal(
    exclusionProblems(
      repoRoot,
      { crates: [{ name: "x" }], tests: [] },
      metadata,
    ).length,
    1,
  );
  assert.equal(nextestFilter({ crates: [], tests: [] }), "all()");
});

test("the Linux network block unshares the network as root and drops back to the caller", () => {
  const [program, args] = offlineCommand(
    {
      uid: "1001",
      gid: "1001",
      home: "/home/runner",
      path: "/usr/bin",
      githubActions: "true",
    },
    ["just", "linux-test"],
  );
  assert.equal(program, "sudo");
  assert.deepEqual(args, [
    "unshare",
    "--net",
    "bash",
    "-c",
    INNER_SCRIPT,
    "offline",
    "1001",
    "1001",
    "/home/runner",
    "/usr/bin",
    "true",
    "just",
    "linux-test",
  ]);
  assert.match(INNER_SCRIPT, /GITHUB_ACTIONS="\$5" "\$\{@:6\}"$/u);
  assert.match(
    INNER_SCRIPT,
    /^ip link set lo up && exec setpriv --reuid="\$1" --regid="\$2"/u,
  );
});

test("tool versions are pinned exactly and match the harness pins and this machine", () => {
  const tools = readTools(repoRoot);
  assert.equal(
    installActionSpec(tools),
    "just@1.59.0,cargo-nextest@0.9.151,cargo-deny@0.20.2,cargo-llvm-cov@0.9.1",
  );
  assert.deepEqual(tools.cargoInstall, { "cargo-mutants": "27.1.0" });
  const lefthookPin = /^version = "([^"]+)"$/mu.exec(
    readFileSync(join(repoRoot, "harness/git-hooks/lefthook.toml"), "utf8"),
  )[1];
  assert.equal(tools.lefthook.version, lefthookPin);
  ["Linux-ARM64", "Linux-X64", "macOS-ARM64"].forEach((key) => {
    const asset = lefthookAsset(tools, key);
    assert.match(
      asset.url,
      new RegExp(`/v${lefthookPin}/lefthook_${lefthookPin}_`, "u"),
    );
    assert.match(asset.sha256, /^[0-9a-f]{64}$/u);
  });
  assert.ok(lefthookAsset(tools, "Windows-X64").problem !== undefined);
  const versions = [
    ["just", ["--version"], `just ${tools.installAction.tools.just}`],
    [
      "cargo",
      ["nextest", "--version"],
      `cargo-nextest ${tools.installAction.tools["cargo-nextest"]}`,
    ],
    [
      "cargo",
      ["deny", "--version"],
      `cargo-deny ${tools.installAction.tools["cargo-deny"]}`,
    ],
    [
      "cargo",
      ["llvm-cov", "--version"],
      `cargo-llvm-cov ${tools.installAction.tools["cargo-llvm-cov"]}`,
    ],
    [
      "cargo",
      ["mutants", "--version"],
      `cargo-mutants ${tools.cargoInstall["cargo-mutants"]}`,
    ],
    ["lefthook", ["version"], lefthookPin],
  ];
  versions.forEach(([program, args, expected]) => {
    const finished = spawnSync(program, args, {
      cwd: repoRoot,
      encoding: "utf8",
      env: childEnvironment(),
    });
    assert.ok(
      finished.stdout.trim().startsWith(expected),
      `${program} ${args.join(" ")}: ${finished.stdout.trim()}`,
    );
  });
});

test("fetch-cargo tries offline verification first for the full lockfile and falls back to network fetch only on miss", () => {
  const warmCalls = [];
  assert.equal(
    fetchCargo("/tmp/warm", (command, args) => {
      warmCalls.push([command, args]);
      return 0;
    }),
    0,
  );
  assert.deepEqual(warmCalls, [["cargo", ["fetch", "--locked", "--offline"]]]);
  const coldCalls = [];
  assert.equal(
    fetchCargo("/tmp/cold", (command, args) => {
      coldCalls.push([command, args]);
      return args.includes("--offline") ? 101 : 0;
    }),
    0,
  );
  assert.deepEqual(coldCalls, [
    ["cargo", ["fetch", "--locked", "--offline"]],
    ["cargo", ["fetch", "--locked"]],
  ]);
  assert.equal(
    fetchCargo("/tmp/fail", (_command, args) =>
      args.includes("--offline") ? 101 : 1,
    ),
    1,
  );
});

test("fetch-macos runs offline-first cargo fetch in parallel with pnpm install then build-dist and fails closed", async () => {
  const calls = [];
  const status = await fetchMacos("/tmp/macos-warm", async (command, args) => {
    calls.push([command, args]);
    return 0;
  });
  assert.equal(status, 0);
  assert.deepEqual(calls, [
    ["cargo", ["fetch", "--locked", "--offline"]],
    ["pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"]],
    [process.execPath, ["harness/ci/build-dist.mjs"]],
  ]);

  const fallbackCalls = [];
  const fallbackStatus = await fetchMacos(
    "/tmp/macos-cold",
    async (command, args) => {
      fallbackCalls.push([command, args]);
      if (command === "cargo" && args.includes("--offline")) return 101;
      return 0;
    },
  );
  assert.equal(fallbackStatus, 0);
  assert.deepEqual(fallbackCalls, [
    ["cargo", ["fetch", "--locked", "--offline"]],
    ["pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"]],
    ["cargo", ["fetch", "--locked"]],
    [process.execPath, ["harness/ci/build-dist.mjs"]],
  ]);

  assert.equal(
    await fetchMacos("/tmp/macos-pnpm-fail", async (command) =>
      command === "pnpm" ? 1 : 0,
    ),
    1,
  );
  assert.equal(
    await fetchMacos("/tmp/macos-cargo-fail", async (command) =>
      command === "cargo" ? 1 : 0,
    ),
    1,
  );
  assert.equal(
    await fetchMacos("/tmp/macos-dist-fail", async (command) =>
      command === process.execPath ? 1 : 0,
    ),
    1,
  );
});

test("the prefetch list comes from the crates the Rust lint examples use offline", () => {
  const tools = readTools(repoRoot);
  const dependencies = prefetchDependencies(
    readFileSync(join(repoRoot, tools.prefetch.source), "utf8"),
  );
  assert.deepEqual(dependencies, [
    { name: "rust_decimal", version: "1.43.0" },
    { name: "num-traits", version: "0.2.19" },
  ]);
  assert.match(
    prefetchManifest(dependencies),
    /\nrust_decimal = \{ version = "=1\.43\.0", default-features = false \}\n/u,
  );
});

const pushTo = (ref, before, sha) => ({
  name: "push",
  ref,
  before,
  sha,
  prBase: "",
  prHead: "",
});

const A = "a".repeat(40);
const B = "b".repeat(40);
const C = "c".repeat(40);

const fakeRepository = ({ exists = true, ancestor = true, tip = C } = {}) => ({
  exists: () => exists,
  isAncestor: () => ancestor,
  remoteTip: () => (tip === "none" ? undefined : tip),
});

test("the base is the previous master tip, origin/master for branches and the target for PRs", () => {
  assert.deepEqual(
    rangeFor(pushTo("refs/heads/master", A, B), fakeRepository()),
    { base: A, head: B, notes: [`master 푸시: 이전 끝 ${A} 기준`] },
  );
  const forced = rangeFor(
    pushTo("refs/heads/master", A, B),
    fakeRepository({ ancestor: false }),
  );
  assert.equal(forced.base, A);
  assert.match(forced.notes[1], /^강제 푸시/u);
  assert.match(
    rangeFor(
      pushTo("refs/heads/master", A, B),
      fakeRepository({ exists: false }),
    ).problem,
    /가져오지 못했다/u,
  );
  assert.match(
    rangeFor(pushTo("refs/heads/master", ZERO, B), fakeRepository()).problem,
    /새로 만들어졌다/u,
  );
  assert.deepEqual(
    rangeFor(pushTo("refs/heads/h-16", ZERO, B), fakeRepository()),
    {
      base: C,
      head: B,
      notes: [`refs/heads/h-16 푸시: origin/master 끝 ${C} 기준 (새 브랜치)`],
    },
  );
  assert.ok(
    rangeFor(pushTo("refs/heads/h-16", A, B), fakeRepository({ tip: "none" }))
      .problem !== undefined,
  );
  assert.deepEqual(
    rangeFor(
      {
        name: "pull_request",
        ref: "",
        before: "",
        sha: C,
        prBase: A,
        prHead: B,
      },
      fakeRepository(),
    ),
    { base: A, head: B, notes: [`PR: 대상 브랜치 끝 ${A} 기준`] },
  );
  assert.ok(
    rangeFor({ ...pushTo("", A, B), name: "schedule" }, fakeRepository())
      .problem !== undefined,
  );
  assert.equal(changedRecently(1000, 1000 + 86400), "yes");
  assert.equal(changedRecently(1000, 1001 + 86400), "no");
});

test("the workflows run full CI on master and merge pushes, signatures on every push, macOS on master pushes and nightly, and notify on failure", () => {
  const ci = workflow("ci.yml");
  const nightly = workflow("nightly.yml");
  assert.deepEqual(ci.on, {
    push: { branches: ["master", "merge/**"] },
    pull_request: { branches: ["master"] },
  });
  assert.equal(ci.jobs.linux.if, "always()");
  for (const name of LINUX_PARTS) assert.equal(ci.jobs[name].if, undefined);
  assert.equal(ci.jobs.signatures, undefined);
  assert.equal(
    ci.jobs.macos.if,
    "github.event_name == 'push' && github.ref == 'refs/heads/master'",
  );
  assert.ok(runs(ci.jobs["linux-static"]).includes("just linux-clippy-check"));
  assert.ok(runs(ci.jobs["linux-arch"]).includes("just linux-arch-check"));
  LINUX_TEST_JOBS.forEach((name, index) =>
    assert.ok(
      runs(ci.jobs[name]).includes(
        `node harness/ci/linux/offline.mjs just base="$BASE" linux-test-part ${index + 1}/${LINUX_TEST_JOBS.length}`,
      ),
    ),
  );
  LINUX_XTASK_JOBS.forEach((name, index) =>
    assert.ok(
      runs(ci.jobs[name]).includes(
        `node harness/ci/linux/offline.mjs just base="$BASE" linux-test-xtask-part ${index + 1}/${LINUX_XTASK_JOBS.length}`,
      ),
    ),
  );
  assert.ok(runs(ci.jobs.macos).includes('just base="$BASE" check-gate macos'));
  const signatures = workflow("signatures.yml");
  assert.deepEqual(signatures.on, {
    push: { branches: ["**"] },
    pull_request: { branches: ["master"] },
  });
  assert.deepEqual(signatures.jobs.signatures.permissions, {
    contents: "read",
    actions: "read",
  });
  const signatureSteps = signatures.jobs.signatures.steps;
  assert.deepEqual(signatureSteps[3].with, {
    ref: "${{ steps.base.outputs.tools }}",
    path: "base-tools",
    "fetch-depth": 1,
    "persist-credentials": false,
  });
  assert.deepEqual(
    signatureSteps.slice(4).map((step) => [step.if, step.run]),
    [
      [
        "hashFiles('base-tools/harness/ci/signatures/from-base.mjs') != ''",
        'node base-tools/harness/ci/signatures/from-base.mjs "$GITHUB_WORKSPACE" "$HEAD" --range-start "$RANGE_START" --base-kind "$BASE_KIND"',
      ],
      [
        "hashFiles('base-tools/harness/ci/signatures/from-base.mjs') == ''",
        "echo '서명 검사 비활성: 기준 checkout에 harness/ci/signatures/from-base.mjs가 없다'",
      ],
    ],
  );
  assert.deepEqual(signatureSteps[4].env, {
    GH_TOKEN: "${{ github.token }}",
    HEAD: "${{ github.event.pull_request.head.sha || github.sha }}",
    RANGE_START: "${{ steps.base.outputs.base }}",
    BASE_KIND: "${{ steps.base.outputs.kind }}",
  });
  assert.equal(
    signatures.jobs.notify.steps[0].with.ref,
    "${{ needs.signatures.outputs.tools }}",
  );
  [ci, nightly, signatures].forEach((file) =>
    assert.match(
      file.jobs.notify.steps[2].run,
      /^node base-tools\/harness\/ci\/notify\.mjs$/u,
    ),
  );
  assert.deepEqual(nightly.on, {
    schedule: [{ cron: "0 18 * * *" }, { cron: "0 14 * * 0" }],
    workflow_dispatch: {
      inputs: {
        mode: {
          description: "변이 검사 범위",
          type: "choice",
          required: true,
          default: "daily",
          options: ["daily", "full"],
        },
      },
    },
  });
  assert.equal(
    nightly.jobs.macos.if,
    "github.event.schedule == '0 18 * * *' && needs.changes.outputs.changed == 'yes'",
  );
  assert.ok(runs(nightly.jobs.macos).includes("just base=HEAD check"));
  assert.ok(
    runs(nightly.jobs.mutants).includes(
      "just mutants-shard ${{ matrix.shard }}",
    ),
  );
  assert.ok(runs(nightly.jobs.linux).includes("just advisory-db-fetch"));
  [
    ci.jobs["linux-static"],
    ...LINUX_XTASK_JOBS.map((name) => ci.jobs[name]),
    nightly.jobs.linux,
    nightly.jobs.macos,
  ].forEach((job) => {
    const steps = runs(job);
    const advisory = steps.indexOf("just advisory-db-fetch");
    const first = steps.findIndex(
      (step) =>
        /^(just|node harness\/ci\/linux)/u.test(step) &&
        step !== "just advisory-db-fetch",
    );
    assert.ok(advisory >= 0 && advisory < first);
  });
  [ci, nightly, workflow("signatures.yml")].forEach((file) => {
    assert.match(file.jobs.notify.if, /^failure\(\)/u);
    assert.deepEqual(file.jobs.notify.permissions, { issues: "write" });
  });
  Object.values(nightly.jobs)
    .flatMap((job) => job.steps)
    .forEach((step) =>
      assert.doesNotMatch(String(step.uses ?? ""), /^actions\/cache/u),
    );
  Object.values(ci.jobs)
    .flatMap((job) => job.steps)
    .filter((step) => String(step.uses ?? "").startsWith("actions/cache"))
    .forEach((step) =>
      assert.match(
        step.uses,
        /^actions\/cache\/(?:restore|save)@55cc8345863c7cc4c66a329aec7e433d2d1c52a9$/u,
      ),
    );
});

const fromBaseCheckout = (made, revision, keysFile) => {
  const tools = join(scratch("signature-tools-"), "tools");
  run(made.directory, "git", ["clone", "--quiet", made.directory, tools]);
  run(tools, "git", ["checkout", "--quiet", "--detach", revision]);
  return {
    tools,
    finished: spawnSync(
      "node",
      [
        join(tools, "harness/ci/signatures/from-base.mjs"),
        made.directory,
        gitIn(made.directory, ["rev-parse", "HEAD"]),
        "--range-start",
        revision,
        "--base-kind",
        "unverified",
        "--owner-keys",
        keysFile,
      ],
      { cwd: repoRoot, encoding: "utf8", env: childEnvironment() },
    ),
  };
};

test("signatures run the verifier of a base checkout and fail when it ends without its summary", () => {
  const made = createRepository();
  const cleanup = [made.directory];
  try {
    [...VERIFIER_FILES, "harness/ci/signatures/from-base.mjs"].forEach((path) =>
      write(made.directory, path, readFileSync(join(repoRoot, path), "utf8")),
    );
    const base = commit(made.directory, "verifier");
    write(made.directory, "owner-keys.txt", "");
    const keysFile = join(made.directory, "owner-keys.txt");
    write(made.directory, VERIFIER, "");
    const head = commit(made.directory, "drop the verifier body");
    const good = fromBaseCheckout(made, base, keysFile);
    cleanup.push(join(good.tools, ".."));
    assert.equal(good.finished.status, 0, good.finished.stderr);
    assert.match(good.finished.stdout, /^서명 검사 비활성: 잠금 시점 없음/mu);
    assert.match(good.finished.stdout, new RegExp(`기준 커밋 ${base}`, "u"));
    assert.match(good.finished.stdout, /^서명 검사: 위반 0건$/mu);
    const silent = fromBaseCheckout(made, head, keysFile);
    cleanup.push(join(silent.tools, ".."));
    assert.equal(silent.finished.status, 1);
    assert.match(silent.finished.stderr, /요약 줄 없이 끝났다/u);
  } finally {
    cleanup.forEach(removeRepository);
  }
});

test("the base runner takes the target, and owner keys come from GitHub with the job token", () => {
  assert.deepEqual(
    parseArguments([
      "r",
      "h",
      "--range-start",
      "s",
      "--base-kind",
      "verified",
      "--owner-keys",
      "f",
    ]),
    {
      repo: join(process.cwd(), "r"),
      head: "h",
      rangeStart: "s",
      passed: ["--base-kind", "verified", "--owner-keys", "f"],
    },
  );
  [
    [],
    ["r"],
    ["r", "h"],
    ["r", "h", "--range-start", "s"],
    ["r", "h", "--base-kind", "verified"],
    ["r", "h", "--range-start", "s", "--base-kind"],
    [
      "r",
      "h",
      "--range-start",
      "s",
      "--base-kind",
      "verified",
      "--owner",
      "me",
    ],
    [
      "r",
      "h",
      "--range-start",
      "s",
      "--range-start",
      "t",
      "--base-kind",
      "verified",
    ],
  ].forEach((args) =>
    assert.ok(parseArguments(args).problem !== undefined, args.join(" ")),
  );
  assert.equal(
    ownerKeysUrl("gihwan-dev"),
    "https://api.github.com/users/gihwan-dev/ssh_signing_keys",
  );
  const [program, args] = ownerKeysRequest("gihwan-dev", "t0ken");
  assert.equal(program, "curl");
  assert.ok(args.includes("Authorization: Bearer t0ken"));
  assert.equal(
    args.at(-1),
    "https://api.github.com/users/gihwan-dev/ssh_signing_keys",
  );
  assert.ok(
    !ownerKeysRequest("gihwan-dev", "")[1].some((arg) =>
      arg.startsWith("Authorization"),
    ),
  );
  assert.ok(fetchedOwnerKeys("", "t")().problem !== undefined);
  assert.ok(fetchedOwnerKeys("a/b", "t")().problem !== undefined);
  assert.equal(
    readFileSync(join(repoRoot, "harness/ci/signatures/owner.txt"), "utf8"),
    "gihwan-dev\n",
  );
  assert.deepEqual(
    ownerKeysFromResponse(
      JSON.stringify([
        { id: 1, key: "ssh-ed25519 AAAA1 title", title: "a" },
        { id: 2, key: "ecdsa-sha2-nistp256 AAAA2" },
        { id: 3 },
      ]),
    ),
    { keys: ["ssh-ed25519 AAAA1", "ecdsa-sha2-nistp256 AAAA2"] },
  );
  assert.ok(ownerKeysFromResponse("{}").problem !== undefined);
  assert.ok(ownerKeysFromResponse("<html>").problem !== undefined);
});

test("failure notices reuse the open issue with exactly the same title", () => {
  const listing = JSON.stringify([
    { number: 3, title: "CI 실패: master" },
    { number: 4, title: "CI 실패: 밤 작업" },
  ]);
  assert.equal(existingIssue(listing, "CI 실패: 밤 작업"), "4");
  assert.equal(existingIssue(listing, "CI 실패"), undefined);
  assert.equal(existingIssue("not json", "CI 실패: master"), undefined);
  assert.equal(
    issueBody("https://example.invalid/run/1", "abc"),
    "실패한 실행: https://example.invalid/run/1\n커밋: abc\n",
  );
});

test("the signature base is the newest master commit a successful signature run verified", () => {
  const made = createRepository();
  try {
    const verified = commit(made.directory, "verified");
    const failed = commit(made.directory, "failed push");
    const head = commit(made.directory, "next push");
    const master = {
      EVENT_NAME: "push",
      REF: "refs/heads/master",
      BEFORE: failed,
      HEAD: head,
    };
    assert.deepEqual(
      runBaseStep(made, master, ["f".repeat(40), verified, made.base]),
      {
        status: 0,
        output: { tools: verified, base: verified, kind: "verified" },
      },
    );
    assert.deepEqual(runBaseStep(made, master, []), {
      status: 0,
      output: { tools: failed, base: failed, kind: "unverified" },
    });
    assert.equal(runBaseStep(made, master, ["f".repeat(40)]).status, 1);
    gitIn(made.directory, [
      "update-ref",
      "refs/remotes/origin/master",
      verified,
    ]);
    gitIn(made.directory, ["checkout", "--quiet", "-b", "feature", made.base]);
    const branch = commit(made.directory, "branch work");
    const push = {
      EVENT_NAME: "push",
      REF: "refs/heads/feature",
      BEFORE: "0".repeat(40),
      HEAD: branch,
    };
    assert.deepEqual(runBaseStep(made, push, [head]), {
      status: 0,
      output: { tools: head, base: made.base, kind: "verified" },
    });
    assert.deepEqual(runBaseStep(made, push, []), {
      status: 0,
      output: { tools: verified, base: made.base, kind: "unverified" },
    });
  } finally {
    removeRepository(made.directory);
  }
});

test("the workflow passes the base kind from its base step to the verifier, so an unverified base with a lock fails", () => {
  const made = createRepository();
  const steps = workflow("signatures.yml").jobs.signatures.steps;
  const runner = steps.find(
    (step) => step.name === "signatures from the base checkout",
  );
  try {
    [...VERIFIER_FILES, "harness/ci/signatures/from-base.mjs"].forEach((path) =>
      write(made.directory, path, readFileSync(join(repoRoot, path), "utf8")),
    );
    write(
      made.directory,
      "harness/ci/signatures/lock-point.txt",
      `${made.base}\n`,
    );
    write(made.directory, ".gitignore", "base-tools/\n");
    const locked = commit(made.directory, "verifier and lock");
    const head = commit(made.directory, "next");
    const outcome = (runs) => {
      const based = runBaseStep(
        made,
        {
          EVENT_NAME: "push",
          REF: "refs/heads/master",
          BEFORE: locked,
          HEAD: head,
        },
        runs,
      );
      removeRepository(join(made.directory, "base-tools"));
      run(made.directory, "git", [
        "clone",
        "--quiet",
        made.directory,
        "base-tools",
      ]);
      run(join(made.directory, "base-tools"), "git", [
        "checkout",
        "--quiet",
        "--detach",
        based.output.tools,
      ]);
      return workflowRun(made, runner, {
        HEAD: head,
        RANGE_START: based.output.base,
        BASE_KIND: based.output.kind,
      });
    };
    const unverified = outcome([]);
    assert.equal(unverified.status, 1, unverified.stdout);
    assert.match(
      unverified.stdout,
      /서명 검사가 통과한 master 커밋이 아닌데 잠금 시점이 기록돼 있다/u,
    );
    const verified = outcome([locked]);
    assert.equal(verified.status, 0, verified.stdout + verified.stderr);
    assert.match(verified.stdout, /^서명 검사: 위반 0건$/mu);
    const missingKind = workflowRun(made, runner, {
      HEAD: head,
      RANGE_START: locked,
      BASE_KIND: "",
    });
    assert.equal(missingKind.status, 1);
    assert.match(missingKind.stderr, /--base-kind verified\|unverified/u);
  } finally {
    removeRepository(made.directory);
  }
});

test("a branch grown from before the lock reads trust data from the verified master commit and fails", () => {
  const made = createRepository();
  const steps = workflow("signatures.yml").jobs.signatures.steps;
  const runner = steps.find(
    (step) => step.name === "signatures from the base checkout",
  );
  try {
    write(made.directory, ".gitignore", "base-tools/\n");
    const old = commit(made.directory, "old, before the verifier");
    [...VERIFIER_FILES, "harness/ci/signatures/from-base.mjs"].forEach((path) =>
      write(made.directory, path, readFileSync(join(repoRoot, path), "utf8")),
    );
    write(made.directory, "harness/ci/signatures/lock-point.txt", `${old}\n`);
    const verified = commit(made.directory, "verifier and lock");
    gitIn(made.directory, [
      "update-ref",
      "refs/remotes/origin/master",
      verified,
    ]);
    gitIn(made.directory, ["checkout", "--quiet", "-b", "attack", made.base]);
    write(made.directory, "justfile", "check:\n    true\n# changed\n");
    const branch = commit(
      made.directory,
      "unsigned protected change from an old fork",
    );
    const based = runBaseStep(
      made,
      {
        EVENT_NAME: "push",
        REF: "refs/heads/attack",
        BEFORE: "0".repeat(40),
        HEAD: branch,
      },
      [verified],
    );
    assert.deepEqual(based.output, {
      tools: verified,
      base: made.base,
      kind: "verified",
    });
    run(made.directory, "git", [
      "clone",
      "--quiet",
      made.directory,
      "base-tools",
    ]);
    run(join(made.directory, "base-tools"), "git", [
      "checkout",
      "--quiet",
      "--detach",
      verified,
    ]);
    const finished = workflowRun(made, runner, {
      HEAD: branch,
      RANGE_START: based.output.base,
      BASE_KIND: based.output.kind,
    });
    assert.equal(finished.status, 1, finished.stdout);
    assert.match(finished.stdout, /의 자손이 아니다/u);
  } finally {
    removeRepository(made.directory);
  }
});

test("pruneStaleWorkspaceDeps keeps active workspace hashes and external crates while pruning old version hashes", () => {
  assert.equal(STALE_ARTIFACT_WINDOW_MS, 30 * 60 * 1000);
  assert.equal(MAX_ACTIVE_HASHES_PER_CRATE, 8);

  const root = mkdtempSync(join(tmpdir(), "prune-stale-deps-"));
  try {
    const deps = join(root, "deps");
    mkdirSync(deps, { recursive: true });
    const seedArtifact = (name, timestampIso) => {
      const full = join(deps, name);
      writeFileSync(full, name);
      const when = new Date(timestampIso);
      utimesSync(full, when, when);
    };
    for (let index = 0; index < 8; index += 1) {
      const hash = `111111111111110${index}`;
      seedArtifact(`libsrc_tauri-${hash}.rlib`, `2026-01-02T12:0${index}:00Z`);
      seedArtifact(`libsrc_tauri-${hash}.d`, `2026-01-02T12:0${index}:00Z`);
    }
    seedArtifact("libsrc_tauri-0000000000000001.rlib", "2026-01-02T11:00:00Z");
    seedArtifact("libsrc_tauri-0000000000000001.d", "2026-01-02T11:00:00Z");
    seedArtifact("libsrc_tauri-0000000000000002.rlib", "2026-01-02T11:55:00Z");
    for (let index = 0; index < 10; index += 1) {
      const hash = `222222222222220${index}`;
      seedArtifact(
        `libserde-${hash}.rlib`,
        index < 2 ? "2026-01-01T00:00:00Z" : "2026-01-02T12:00:00Z",
      );
    }

    const removed = pruneStaleWorkspaceDeps(deps, new Set(["src-tauri"]));
    assert.equal(removed, 2);
    assert.equal(
      existsSync(join(deps, "libsrc_tauri-0000000000000001.rlib")),
      false,
    );
    assert.equal(
      existsSync(join(deps, "libsrc_tauri-0000000000000001.d")),
      false,
    );
    assert.equal(
      existsSync(join(deps, "libsrc_tauri-0000000000000002.rlib")),
      true,
    );
    for (let index = 0; index < 8; index += 1) {
      const hash = `111111111111110${index}`;
      assert.equal(existsSync(join(deps, `libsrc_tauri-${hash}.rlib`)), true);
    }
    for (let index = 0; index < 10; index += 1) {
      const hash = `222222222222220${index}`;
      assert.equal(existsSync(join(deps, `libserde-${hash}.rlib`)), true);
    }
    assert.equal(
      pruneStaleWorkspaceDeps(join(root, "missing"), new Set(["src-tauri"])),
      0,
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("readWorkspaceTargetPrefixes collects explicit bin/test/lib and convention bin/tests targets and prunes gen_bindings without touching external lib rlibs", () => {
  const realPrefixes = readWorkspaceTargetPrefixes(repoRoot);
  assert.equal(realPrefixes.libraryPrefixes.has("src_tauri"), true);
  assert.equal(realPrefixes.binaryPrefixes.has("gen_bindings"), true);
  assert.equal(realPrefixes.binaryPrefixes.has("fake_ai_cli"), true);
  assert.equal(realPrefixes.binaryPrefixes.has("compile_boundary"), true);

  const root = mkdtempSync(join(tmpdir(), "workspace-target-prefixes-"));
  try {
    mkdirSync(join(root, "crates", "app", "src", "bin", "nested-cli"), {
      recursive: true,
    });
    mkdirSync(join(root, "crates", "app", "tests", "suite-nested"), {
      recursive: true,
    });
    writeFileSync(
      join(root, "Cargo.toml"),
      '[workspace]\nmembers = ["crates/app"]\n',
    );
    writeFileSync(
      join(root, "crates", "app", "Cargo.toml"),
      [
        "[package]",
        'name = "demo-app"',
        "",
        "[lib]",
        'name = "demo_custom_lib"',
        "",
        "[[bin]]",
        'name = "explicit-bin"',
        "",
        "[[test]]",
        'name = "explicit-it"',
        "",
      ].join("\n"),
    );
    writeFileSync(
      join(root, "crates", "app", "src", "bin", "gen-bindings.rs"),
      "fn main() {}\n",
    );
    writeFileSync(
      join(root, "crates", "app", "src", "bin", "nested-cli", "main.rs"),
      "fn main() {}\n",
    );
    writeFileSync(join(root, "crates", "app", "tests", "ecos-secret.rs"), "");
    writeFileSync(join(root, "crates", "app", "tests", "core.rs"), "");
    writeFileSync(
      join(root, "crates", "app", "tests", "suite-nested", "main.rs"),
      "",
    );

    const prefixes = readWorkspaceTargetPrefixes(root);
    assert.deepEqual([...prefixes.libraryPrefixes].sort(), [
      "demo_app",
      "demo_custom_lib",
    ]);
    assert.deepEqual([...prefixes.binaryPrefixes].sort(), [
      "core",
      "demo_app",
      "ecos_secret",
      "explicit_bin",
      "explicit_it",
      "gen_bindings",
      "nested_cli",
      "suite_nested",
    ]);

    const deps = join(root, "target", "debug", "deps");
    mkdirSync(deps, { recursive: true });
    const seed = (name, timestampIso) => {
      const full = join(deps, name);
      writeFileSync(full, name);
      const when = new Date(timestampIso);
      utimesSync(full, when, when);
    };
    for (let index = 0; index < 8; index += 1) {
      const hash = `111111111111110${index}`;
      seed(`gen_bindings-${hash}`, `2026-01-02T12:0${index}:00Z`);
      seed(`gen_bindings-${hash}.d`, `2026-01-02T12:0${index}:00Z`);
      seed(`ecos_secret-${hash}`, `2026-01-02T12:0${index}:00Z`);
      seed(`libcore-${hash}.rlib`, `2026-01-02T12:0${index}:00Z`);
    }
    seed("gen_bindings-0000000000000001", "2026-01-02T11:00:00Z");
    seed("gen_bindings-0000000000000001.d", "2026-01-02T11:00:00Z");
    seed("ecos_secret-0000000000000001", "2026-01-02T11:00:00Z");
    seed("libcore-0000000000000001.rlib", "2026-01-02T11:00:00Z");

    const removed = pruneStaleWorkspaceDeps(deps, prefixes);
    assert.equal(removed, 3);
    assert.equal(
      existsSync(join(deps, "gen_bindings-0000000000000001")),
      false,
    );
    assert.equal(
      existsSync(join(deps, "gen_bindings-0000000000000001.d")),
      false,
    );
    assert.equal(existsSync(join(deps, "ecos_secret-0000000000000001")), false);
    assert.equal(existsSync(join(deps, "libcore-0000000000000001.rlib")), true);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("build-dist skips unchanged builds via stamp outside dist and preserves mtimes for unchanged files", () => {
  const root = mkdtempSync(join(tmpdir(), "build-dist-test-"));
  try {
    mkdirSync(join(root, "apps", "desktop", "src"), { recursive: true });
    writeFileSync(
      join(root, "apps", "desktop", "index.html"),
      "<html>v1</html>\n",
    );
    writeFileSync(
      join(root, "apps", "desktop", "src", "main.ts"),
      "export const v = 1;\n",
    );

    let viteCalls = 0;
    const fakeVite = (_repoRoot, outDir) => {
      viteCalls += 1;
      mkdirSync(join(outDir, "assets"), { recursive: true });
      writeFileSync(join(outDir, "index.html"), "<html>built</html>\n");
      writeFileSync(
        join(outDir, "assets", "app.js"),
        readFileSync(join(root, "apps", "desktop", "src", "main.ts"), "utf8"),
      );
      return 0;
    };

    const first = buildDist(root, fakeVite);
    assert.equal(first.status, 0);
    assert.equal(first.skipped, false);
    assert.equal(first.written, 2);
    assert.equal(viteCalls, 1);
    assert.equal(existsSync(join(root, STAMP_FILE)), true);
    assert.equal(existsSync(join(root, DIST_DIR, ".dist-stamp")), false);

    const oldTime = new Date("2020-01-01T00:00:00Z");
    const htmlPath = join(root, DIST_DIR, "index.html");
    utimesSync(htmlPath, oldTime, oldTime);

    const second = buildDist(root, fakeVite);
    assert.equal(second.status, 0);
    assert.equal(second.skipped, true);
    assert.equal(viteCalls, 1);

    writeFileSync(
      join(root, "apps", "desktop", "src", "main.ts"),
      "export const v = 2;\n",
    );
    const third = buildDist(root, fakeVite);
    assert.equal(third.status, 0);
    assert.equal(third.skipped, false);
    assert.equal(third.written, 1);
    assert.equal(third.unchanged, 1);
    assert.equal(viteCalls, 2);

    const srcDir = join(root, "sync-src");
    const dstDir = join(root, "sync-dst");
    mkdirSync(join(srcDir, "sub"), { recursive: true });
    mkdirSync(join(dstDir, "stale"), { recursive: true });
    writeFileSync(join(srcDir, "sub", "same.txt"), "same");
    writeFileSync(join(dstDir, "stale", "old.txt"), "old");
    const synced = syncDirectoryPreserveMtime(srcDir, dstDir);
    assert.deepEqual(synced, { written: 1, unchanged: 0, removed: 1 });
    assert.equal(existsSync(join(dstDir, "stale")), false);

    assert.equal(buildDist(root, () => 1).skipped, true);
    writeFileSync(
      join(root, "apps", "desktop", "src", "main.ts"),
      "export const v = 3;\n",
    );
    assert.equal(buildDist(root, () => 1).status, 1);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("build-dist fails closed on input or staging symlinks and never follows or skips target dist symlinks", () => {
  const scratch = mkdtempSync(join(tmpdir(), "build-dist-symlink-"));
  const root = join(scratch, "repo");
  const outside = join(scratch, "outside");
  try {
    mkdirSync(join(root, "apps", "desktop", "src"), { recursive: true });
    mkdirSync(join(outside, "dir"), { recursive: true });
    const outsideFile = join(outside, "secret.txt");
    const outsideDirFile = join(outside, "dir", "keep.txt");
    writeFileSync(outsideFile, "outside-original");
    writeFileSync(outsideDirFile, "outside-dir-original");
    writeFileSync(
      join(root, "apps", "desktop", "index.html"),
      "<html>v1</html>\n",
    );
    writeFileSync(
      join(root, "apps", "desktop", "src", "main.ts"),
      "export const v = 1;\n",
    );

    const makeVite = (files) => (_repoRoot, outDir) => {
      for (const [rel, content] of Object.entries(files)) {
        const full = join(outDir, rel);
        mkdirSync(join(full, ".."), { recursive: true });
        writeFileSync(full, content);
      }
      return 0;
    };

    const standardVite = makeVite({
      "index.html": "<html>built</html>\n",
      "assets/app.js": "console.log(1);\n",
    });

    const initial = buildDist(root, standardVite);
    assert.equal(initial.status, 0);
    assert.equal(initial.skipped, false);
    assert.equal(buildDist(root, standardVite).skipped, true);

    const distPath = join(root, DIST_DIR);

    symlinkSync(outsideFile, join(distPath, "extra-link"));
    const withExtraLink = buildDist(root, standardVite);
    assert.equal(withExtraLink.status, 0);
    assert.equal(withExtraLink.skipped, false);
    assert.equal(existsSync(join(distPath, "extra-link")), false);
    assert.equal(readFileSync(outsideFile, "utf8"), "outside-original");
    assert.equal(buildDist(root, standardVite).skipped, true);

    rmSync(join(distPath, "index.html"));
    symlinkSync(outsideFile, join(distPath, "index.html"));
    const withFileLink = buildDist(root, standardVite);
    assert.equal(withFileLink.status, 0);
    assert.equal(withFileLink.skipped, false);
    assert.equal(
      lstatSync(join(distPath, "index.html")).isSymbolicLink(),
      false,
    );
    assert.equal(
      readFileSync(join(distPath, "index.html"), "utf8"),
      "<html>built</html>\n",
    );
    assert.equal(readFileSync(outsideFile, "utf8"), "outside-original");

    symlinkSync(join(outside, "does-not-exist"), join(distPath, "broken-link"));
    const withBrokenLink = buildDist(root, standardVite);
    assert.equal(withBrokenLink.status, 0);
    assert.equal(withBrokenLink.skipped, false);
    assert.throws(() => lstatSync(join(distPath, "broken-link")), {
      code: "ENOENT",
    });

    rmSync(join(distPath, "assets"), { recursive: true, force: true });
    symlinkSync(join(outside, "dir"), join(distPath, "assets"));
    const withDirLink = buildDist(root, standardVite);
    assert.equal(withDirLink.status, 0);
    assert.equal(withDirLink.skipped, false);
    assert.equal(lstatSync(join(distPath, "assets")).isSymbolicLink(), false);
    assert.equal(lstatSync(join(distPath, "assets")).isDirectory(), true);
    assert.equal(readFileSync(outsideDirFile, "utf8"), "outside-dir-original");
    assert.equal(existsSync(join(outside, "dir", "app.js")), false);

    mkdirSync(join(distPath, "swap-entry"), { recursive: true });
    symlinkSync(outsideFile, join(distPath, "swap-entry", "inner-link"));
    const dirReplacedByFileVite = makeVite({
      "index.html": "<html>built</html>\n",
      "swap-entry": "plain-file-content\n",
    });
    const withDirToFile = buildDist(root, dirReplacedByFileVite);
    assert.equal(withDirToFile.status, 0);
    assert.equal(withDirToFile.skipped, false);
    assert.equal(lstatSync(join(distPath, "swap-entry")).isFile(), true);
    assert.equal(
      readFileSync(join(distPath, "swap-entry"), "utf8"),
      "plain-file-content\n",
    );
    assert.equal(readFileSync(outsideFile, "utf8"), "outside-original");

    writeFileSync(
      join(root, "apps", "desktop", "src", "main.ts"),
      "export const v = 2;\n",
    );
    const stagingSymlinkVite = (_repoRoot, outDir) => {
      mkdirSync(outDir, { recursive: true });
      writeFileSync(join(outDir, "index.html"), "<html>built</html>\n");
      symlinkSync(outsideFile, join(outDir, "evil.js"));
      return 0;
    };
    assert.throws(() => buildDist(root, stagingSymlinkVite), /심볼릭 링크/u);

    symlinkSync(
      join(outside, "dangling-input"),
      join(root, "apps", "desktop", "src", "dangling.ts"),
    );
    assert.throws(() => buildDist(root, standardVite), /심볼릭 링크/u);
    rmSync(join(root, "apps", "desktop", "src", "dangling.ts"));

    symlinkSync(outsideFile, join(root, "apps", "desktop", "src", "linked.ts"));
    assert.throws(() => buildDist(root, standardVite), /심볼릭 링크/u);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});

test("build-dist hashes and cleans node_modules entries under dist and rejects symlinks inside src or public node_modules", () => {
  const scratch = mkdtempSync(join(tmpdir(), "build-dist-nm-"));
  const root = join(scratch, "repo");
  const outside = join(scratch, "outside");
  try {
    mkdirSync(join(root, "apps", "desktop", "src"), { recursive: true });
    mkdirSync(join(root, "apps", "desktop", "public"), { recursive: true });
    mkdirSync(outside, { recursive: true });
    const outsideFile = join(outside, "leak.js");
    writeFileSync(outsideFile, "export const leak = 1;\n");
    writeFileSync(
      join(root, "apps", "desktop", "index.html"),
      "<html>v1</html>\n",
    );
    writeFileSync(
      join(root, "apps", "desktop", "src", "main.ts"),
      "export const v = 1;\n",
    );
    const vite = (_repoRoot, outDir) => {
      mkdirSync(outDir, { recursive: true });
      writeFileSync(join(outDir, "index.html"), "<html>built</html>\n");
      return 0;
    };

    assert.equal(buildDist(root, vite).skipped, false);
    assert.equal(buildDist(root, vite).skipped, true);

    const injectedDir = join(root, DIST_DIR, "node_modules");
    mkdirSync(injectedDir, { recursive: true });
    writeFileSync(join(injectedDir, "injected.js"), "alert(1);\n");
    const cleaned = buildDist(root, vite);
    assert.equal(cleaned.status, 0);
    assert.equal(cleaned.skipped, false);
    assert.equal(existsSync(join(injectedDir, "injected.js")), false);
    assert.equal(existsSync(injectedDir), false);
    assert.equal(buildDist(root, vite).skipped, true);

    symlinkSync(outside, join(root, "apps", "desktop", "src", "node_modules"));
    assert.throws(() => buildDist(root, vite), /심볼릭 링크/u);
    rmSync(join(root, "apps", "desktop", "src", "node_modules"));

    symlinkSync(
      outside,
      join(root, "apps", "desktop", "public", "node_modules"),
    );
    assert.throws(() => buildDist(root, vite), /심볼릭 링크/u);
    rmSync(join(root, "apps", "desktop", "public", "node_modules"));
    assert.equal(readFileSync(outsideFile, "utf8"), "export const leak = 1;\n");
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});

test("build-dist cleans Unix sockets inside target dist without blocking and fails closed on special files in inputs", async () => {
  const scratch = mkdtempSync(join(tmpdir(), "bds-"));
  const root = join(scratch, "r");
  const servers = [];
  const bindSocket = (socketPath) =>
    new Promise((resolveServer, rejectServer) => {
      const server = createServer();
      server.once("error", rejectServer);
      server.listen(socketPath, () => {
        servers.push(server);
        resolveServer(server);
      });
    });
  try {
    mkdirSync(join(root, "apps", "desktop", "src"), { recursive: true });
    writeFileSync(
      join(root, "apps", "desktop", "index.html"),
      "<html>v1</html>\n",
    );
    writeFileSync(
      join(root, "apps", "desktop", "src", "main.ts"),
      "export const v = 1;\n",
    );
    const vite = (_repoRoot, outDir) => {
      mkdirSync(outDir, { recursive: true });
      writeFileSync(join(outDir, "index.html"), "<html>built</html>\n");
      return 0;
    };

    assert.equal(buildDist(root, vite).skipped, false);
    assert.equal(buildDist(root, vite).skipped, true);

    const distSock = join(root, DIST_DIR, "s.sock");
    await bindSocket(distSock);
    const recovered = buildDist(root, vite);
    assert.equal(recovered.status, 0);
    assert.equal(recovered.skipped, false);
    assert.throws(() => lstatSync(distSock), { code: "ENOENT" });
    assert.equal(
      readFileSync(join(root, DIST_DIR, "index.html"), "utf8"),
      "<html>built</html>\n",
    );

    const srcSock = join(root, "apps", "desktop", "src", "s.sock");
    await bindSocket(srcSock);
    assert.throws(() => buildDist(root, vite), /특수 엔트리/u);
  } finally {
    await Promise.all(
      servers.map(
        (server) =>
          new Promise((resolveClose) => {
            server.close(() => resolveClose());
          }),
      ),
    );
    rmSync(scratch, { recursive: true, force: true });
  }
});

test("build-dist fails closed when root or any intermediate ancestor of target or dist is a symlink", () => {
  const scratch = mkdtempSync(join(tmpdir(), "build-dist-ancestor-"));
  const outside = join(scratch, "outside");
  try {
    mkdirSync(outside, { recursive: true });
    const outsideKeep = join(outside, "keep.txt");
    writeFileSync(outsideKeep, "untouched");

    const vite = (_repoRoot, outDir) => {
      mkdirSync(outDir, { recursive: true });
      writeFileSync(join(outDir, "index.html"), "<html>built</html>\n");
      return 0;
    };

    const targetLinkRepo = join(scratch, "repo-target-link");
    mkdirSync(join(targetLinkRepo, "apps", "desktop", "src"), {
      recursive: true,
    });
    writeFileSync(
      join(targetLinkRepo, "apps", "desktop", "index.html"),
      "<html>v1</html>\n",
    );
    symlinkSync(outside, join(targetLinkRepo, "target"));
    assert.throws(
      () => buildDist(targetLinkRepo, vite),
      /중간 경로의 심볼릭 링크/u,
    );
    assert.equal(existsSync(join(outside, ".dist-stamp")), false);
    assert.equal(readFileSync(outsideKeep, "utf8"), "untouched");

    const desktopLinkRepo = join(scratch, "repo-desktop-link");
    mkdirSync(join(desktopLinkRepo, "apps"), { recursive: true });
    symlinkSync(outside, join(desktopLinkRepo, "apps", "desktop"));
    assert.throws(
      () => buildDist(desktopLinkRepo, vite),
      /중간 경로의 심볼릭 링크/u,
    );
    assert.equal(existsSync(join(outside, "dist")), false);
    assert.equal(readFileSync(outsideKeep, "utf8"), "untouched");

    const appsLinkRepo = join(scratch, "repo-apps-link");
    mkdirSync(appsLinkRepo, { recursive: true });
    symlinkSync(outside, join(appsLinkRepo, "apps"));
    assert.throws(
      () => buildDist(appsLinkRepo, vite),
      /중간 경로의 심볼릭 링크/u,
    );
    assert.equal(readFileSync(outsideKeep, "utf8"), "untouched");

    const rootLink = join(scratch, "repo-root-link");
    symlinkSync(outside, rootLink);
    assert.throws(
      () => buildDist(rootLink, vite),
      /유효한 루트 디렉터리가 아니다/u,
    );
    assert.equal(readFileSync(outsideKeep, "utf8"), "untouched");
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});
