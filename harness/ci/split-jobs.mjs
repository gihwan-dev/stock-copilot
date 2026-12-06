export const LINUX_TEST_PARTS = 4;

export const APP_SHARDS = 3;

const numbered = (prefix, count) =>
  Array.from({ length: count }, (_, index) => `${prefix}-${index + 1}`);

export const LINUX_TEST_JOBS = numbered("linux-test", LINUX_TEST_PARTS);

export const APP_JOBS = numbered("merge-gate-app", APP_SHARDS);

export const LINUX_PARTS = [
  "linux-static",
  "linux-visual",
  ...LINUX_TEST_JOBS,
  "linux-coverage",
];

export const GATE_PARTS = [
  "merge-gate-static",
  "merge-gate-macos-rust",
  ...APP_JOBS,
  "merge-gate-hooks",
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
  "linux-coverage": ["linux coverage without network", "checked"],
  linux: ["verdict"],
  "merge-gate-static": ["branch checkout", "just gate-static", "checked"],
  "merge-gate-macos-rust": [
    "branch checkout",
    "just check-gate macos-rust",
    "checked",
  ],
  ...Object.fromEntries(
    APP_JOBS.map((job) => [
      job,
      ["branch checkout", "just check-gate app", "checked"],
    ]),
  ),
  "merge-gate-hooks": ["branch checkout", "just check-gate hooks", "checked"],
  "merge-gate": ["verdict"],
};
