export const LINUX_TEST_PARTS = 3;

export const LINUX_XTASK_PARTS = 2;

export const LINUX_COVERAGE_PARTS = 4;

export const SCREEN_SHARDS = 2;

export const APP_LINUX_SHARDS = 2;

export const HOOKS_LINUX_PARTS = 1;

const numbered = (prefix, count) =>
  Array.from({ length: count }, (_, index) => `${prefix}-${index + 1}`);

export const LINUX_TEST_JOBS = numbered("linux-test", LINUX_TEST_PARTS);

export const LINUX_XTASK_JOBS = numbered("linux-test-xtask", LINUX_XTASK_PARTS);

export const LINUX_COVERAGE_JOBS = numbered(
  "linux-coverage",
  LINUX_COVERAGE_PARTS,
);

export const SCREEN_JOBS = numbered("merge-gate-screen", SCREEN_SHARDS);

export const APP_LINUX_JOBS = numbered(
  "merge-gate-app-linux",
  APP_LINUX_SHARDS,
);

export const HOOKS_LINUX_JOBS = numbered(
  "merge-gate-hooks-linux",
  HOOKS_LINUX_PARTS,
);

export const LINUX_PARTS = [
  "linux-static",
  "linux-arch",
  "linux-visual",
  ...LINUX_TEST_JOBS,
  ...LINUX_XTASK_JOBS,
  ...LINUX_COVERAGE_JOBS,
];

export const GATE_SCOPE_JOB = "merge-gate-scope";

export const GATE_MACOS_SCOPE_CONDITION =
  "needs.merge-gate-scope.outputs.heavy != 'no'";

export const GATE_APPROVAL_SKIPPED_JOBS = ["merge-gate-macos"];

export const GATE_PARTS = [
  "merge-gate-static",
  "merge-gate-test-diff",
  "merge-gate-macos",
  ...SCREEN_JOBS,
  ...APP_LINUX_JOBS,
  ...HOOKS_LINUX_JOBS,
];

export const GATE_NEEDS = [GATE_SCOPE_JOB, ...GATE_PARTS];

export const PART_STEPS = {
  "linux-static": ["hook config and hashes", "linux clippy check", "checked"],
  "linux-arch": ["linux arch check", "checked"],
  "linux-visual": ["container visual regression", "checked"],
  ...Object.fromEntries(
    LINUX_TEST_JOBS.map((job) => [
      job,
      ["linux tests without network", "checked"],
    ]),
  ),
  ...Object.fromEntries(
    LINUX_XTASK_JOBS.map((job) => [
      job,
      ["linux xtask tests without network", "checked"],
    ]),
  ),
  ...Object.fromEntries(
    LINUX_COVERAGE_JOBS.map((job) => [
      job,
      ["linux coverage without network", "coverage shard emit", "checked"],
    ]),
  ),
  linux: ["verdict", "coverage merge"],
  [GATE_SCOPE_JOB]: ["scope", "checked"],
  "merge-gate-static": ["branch checkout", "just check-gate static", "checked"],
  "merge-gate-test-diff": [
    "branch checkout",
    "just check-gate test-diff-linux",
    "checked",
  ],
  "merge-gate-macos": ["branch checkout", "just check-gate macos", "checked"],
  ...Object.fromEntries(
    SCREEN_JOBS.map((job) => [
      job,
      ["branch checkout", "just check-gate screen", "checked"],
    ]),
  ),
  ...Object.fromEntries(
    APP_LINUX_JOBS.map((job) => [
      job,
      ["branch checkout", "just check-gate app-linux", "checked"],
    ]),
  ),
  "merge-gate-hooks-linux-1": [
    "branch checkout",
    "just check-gate hooks-linux-1",
    "checked",
  ],
  "merge-gate": ["verdict"],
};

export const PR_EVENT_CONDITION = "github.event_name == 'pull_request'";

export const PR_SCREEN_JOBS = numbered("pr-screen", SCREEN_SHARDS);

export const PR_APP_LINUX_JOBS = numbered("pr-app-linux", APP_LINUX_SHARDS);

export const PR_HOOKS_LINUX_JOBS = numbered(
  "pr-hooks-linux",
  HOOKS_LINUX_PARTS,
);

export const PR_PARTS = {
  "pr-static": "merge-gate-static",
  ...Object.fromEntries(
    PR_SCREEN_JOBS.map((job, index) => [job, SCREEN_JOBS[index]]),
  ),
  ...Object.fromEntries(
    PR_APP_LINUX_JOBS.map((job, index) => [job, APP_LINUX_JOBS[index]]),
  ),
  ...Object.fromEntries(
    PR_HOOKS_LINUX_JOBS.map((job, index) => [job, HOOKS_LINUX_JOBS[index]]),
  ),
};

export const MASTER_SCREEN_JOBS = numbered("master-screen", SCREEN_SHARDS);

export const MASTER_APP_LINUX_JOBS = numbered(
  "master-app-linux",
  APP_LINUX_SHARDS,
);

export const MASTER_HOOKS_LINUX_JOBS = numbered(
  "master-hooks-linux",
  HOOKS_LINUX_PARTS,
);

export const MASTER_EXTRA_JOBS = [
  "master-static",
  ...MASTER_SCREEN_JOBS,
  ...MASTER_APP_LINUX_JOBS,
  ...MASTER_HOOKS_LINUX_JOBS,
];

export const MASTER_EXTRA_STEPS = {
  "master-static": [
    "just check-gate static",
    "just check-gate test-diff-linux",
  ],
  ...Object.fromEntries(
    MASTER_SCREEN_JOBS.map((job) => [job, ["just check-gate screen"]]),
  ),
  ...Object.fromEntries(
    MASTER_APP_LINUX_JOBS.map((job) => [job, ["just check-gate app-linux"]]),
  ),
  ...Object.fromEntries(
    MASTER_HOOKS_LINUX_JOBS.map((job, index) => [
      job,
      [`just check-gate hooks-linux-${index + 1}`],
    ]),
  ),
};
