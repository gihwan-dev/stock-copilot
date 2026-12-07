export const LINUX_TEST_PARTS = 6;

export const SCREEN_SHARDS = 2;

export const APP_LINUX_SHARDS = 4;

export const HOOKS_LINUX_PARTS = 2;

const numbered = (prefix, count) =>
  Array.from({ length: count }, (_, index) => `${prefix}-${index + 1}`);

export const LINUX_TEST_JOBS = numbered("linux-test", LINUX_TEST_PARTS);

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
  "linux-visual",
  ...LINUX_TEST_JOBS,
  "linux-test-xtask",
  "linux-coverage",
];

export const GATE_PARTS = [
  "merge-gate-static",
  "merge-gate-macos-rust",
  "merge-gate-macos-app",
  ...SCREEN_JOBS,
  ...APP_LINUX_JOBS,
  ...HOOKS_LINUX_JOBS,
];

export const PART_STEPS = {
  "linux-static": ["hook config and hashes", "linux check", "checked"],
  "linux-visual": ["container visual regression", "checked"],
  ...Object.fromEntries(
    LINUX_TEST_JOBS.map((job) => [
      job,
      ["linux tests without network", "checked"],
    ]),
  ),
  "linux-test-xtask": ["linux xtask tests without network", "checked"],
  "linux-coverage": ["linux coverage without network", "checked"],
  linux: ["verdict"],
  "merge-gate-static": ["branch checkout", "just check-gate static", "checked"],
  "merge-gate-macos-rust": [
    "branch checkout",
    "just check-gate macos-rust",
    "checked",
  ],
  "merge-gate-macos-app": [
    "branch checkout",
    "just check-gate macos-app",
    "checked",
  ],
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
  "merge-gate-hooks-linux-2": [
    "branch checkout",
    "just check-gate hooks-linux-2",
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
