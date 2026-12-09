import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";
import {
  installActionSpec,
  installActionX64MutantsSpec,
  readTools,
} from "../tools.mjs";

export const POLICY_FILE = "harness/ci/workflow-policy/policy.json";

export const GITHUB_DIRECTORY = ".github";

export const RULES = [
  "not-canonical-json",
  "unknown-key",
  "missing-key",
  "event",
  "permissions",
  "job-permissions",
  "runner",
  "timeout",
  "strategy",
  "needs",
  "condition",
  "step-shape",
  "command",
  "expression",
  "secrets",
  "unlisted-action",
  "action-input",
  "environment",
  "checkout-credentials",
  "cache",
  "tool-versions",
  "expected",
  "unlisted-file",
  "missing-file",
];

const PINNED_ACTION = /^([^@\s]+)@([0-9a-f]{40})$/u;

export const CACHE_SAVE_CONDITION =
  "github.event_name == 'push' && github.ref == 'refs/heads/master'";

export const MACOS_CACHE_PRUNE_CONDITION =
  "(success() || failure()) && github.event_name == 'push' && github.ref == 'refs/heads/master' && steps.scope.outputs.heavy != 'no'";

export const MACOS_CACHE_SAVE_CONDITION =
  "(success() || failure()) && github.event_name == 'push' && github.ref == 'refs/heads/master' && steps.scope.outputs.heavy != 'no' && steps.cache-prune.outputs.ready == 'yes'";

export const CACHE_TRUST_STEP = "node harness/ci/build-cache.mjs restore";
export const CACHE_GUARD_STEP = "node harness/ci/build-cache.mjs guard";
export const CACHE_PRUNE_STEP = "node harness/ci/build-cache.mjs prune";
const CACHE_GUARD_ALLOWED = (id) => `steps.${id}.outputs.allowed == 'yes'`;

const guardedCondition = (guard) =>
  typeof guard?.id === "string"
    ? guard.if === undefined
      ? CACHE_GUARD_ALLOWED(guard.id)
      : `${guard.if} && ${CACHE_GUARD_ALLOWED(guard.id)}`
    : undefined;

const textUsesStepOutput = (value, stepId) => {
  if (typeof value !== "string" || typeof stepId !== "string") return false;
  const escaped = stepId.replace(/[.*+?^${}()|[\]\\]/gu, "\\$&");
  return new RegExp(
    `\\$\\{\\{\\s*steps\\.${escaped}\\.outputs\\.[a-z0-9_-]+\\s*\\}\\}`,
    "u",
  ).test(value);
};

const restoreTrusted = (steps, index) => {
  const restore = steps[index];
  const guard = steps[index - 1];
  const times = steps[index + 1];
  const condition = guardedCondition(guard);
  return (
    guard?.run === CACHE_GUARD_STEP &&
    Object.keys(guard.env ?? {}).every((name) => name === "GH_TOKEN") &&
    condition !== undefined &&
    restore.if === condition &&
    textUsesStepOutput(restore.with?.key, guard.id) &&
    (restore.with?.["restore-keys"] === undefined ||
      textUsesStepOutput(restore.with["restore-keys"], guard.id)) &&
    times?.run === CACHE_TRUST_STEP &&
    times.if === condition &&
    typeof restore.id === "string" &&
    times.env?.CACHE_KEY ===
      `\${{ steps.${restore.id}.outputs.cache-matched-key }}` &&
    steps
      .slice(0, index)
      .every((earlier) => !/^just |cargo /u.test(earlier.run ?? ""))
  );
};

const actionName = (step) => String(step?.uses ?? "").split("@")[0];

const macosSaveTrusted = (steps, index) => {
  const save = steps[index];
  const prune = steps[index - 1];
  return (
    save.if === MACOS_CACHE_SAVE_CONDITION &&
    prune?.id === "cache-prune" &&
    prune.run === CACHE_PRUNE_STEP &&
    prune.if === MACOS_CACHE_PRUNE_CONDITION &&
    textUsesStepOutput(save.with?.key, prune.id) &&
    isDeepStrictEqual(prune.env, {
      CHECK_OUTCOME: "${{ steps.check.outcome }}",
    }) &&
    steps.slice(0, index - 1).some((earlier) => earlier?.id === "check")
  );
};

const linuxSaveTrusted = (steps, index) => {
  const save = steps[index];
  const prune = steps[index - 1];
  return (
    save.if === CACHE_SAVE_CONDITION &&
    prune?.id === "cache-prune" &&
    prune.run === CACHE_PRUNE_STEP &&
    prune.if === CACHE_SAVE_CONDITION &&
    textUsesStepOutput(save.with?.key, prune.id) &&
    prune.env === undefined
  );
};

const cacheFindings = (path, name, job) => {
  const steps = Array.isArray(job.steps) ? job.steps : [];
  return steps.flatMap((step, index) => {
    const action = actionName(step);
    if (action === "actions/cache/save")
      return path === ".github/workflows/ci.yml" &&
        (name === "macos"
          ? macosSaveTrusted(steps, index)
          : linuxSaveTrusted(steps, index))
        ? []
        : [finding("cache", name)];
    if (action === "actions/cache/restore")
      return restoreTrusted(steps, index) ? [] : [finding("cache", name)];
    return [];
  });
};

const SECRETS = /\bsecrets\b/u;

export const readPolicy = (root) =>
  JSON.parse(readFileSync(join(root, POLICY_FILE), "utf8"));

const isObject = (value) =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const finding = (rule, detail) =>
  detail === undefined ? rule : `${rule}:${detail}`;

const keyFindings = (value, allowed, required, where) =>
  isObject(value)
    ? [
        ...Object.keys(value)
          .filter((key) => !allowed.includes(key))
          .map((key) => finding("unknown-key", `${where}.${key}`)),
        ...required
          .filter((key) => !(key in value))
          .map((key) => finding("missing-key", `${where}.${key}`)),
      ]
    : [finding("missing-key", where)];

const valueFindings = (values, policy, where) =>
  Object.values(isObject(values) ? values : {}).flatMap((value) =>
    typeof value === "string" &&
    (!value.includes("${{") || policy.expressions.includes(value))
      ? []
      : typeof value === "number" || typeof value === "boolean"
        ? []
        : [finding("expression", where)],
  );

const eventFindings = (on, policy) => {
  if (!isObject(on)) {
    return [finding("event", String(on))];
  }
  return Object.entries(on).flatMap(([event, options]) => {
    const allowed = policy.events[event];
    if (allowed === undefined) {
      return [finding("event", event)];
    }
    if (event === "schedule") {
      return Array.isArray(options) &&
        options.every(
          (entry) =>
            isObject(entry) &&
            Object.keys(entry).length === 1 &&
            policy.schedules.includes(entry.cron),
        )
        ? []
        : [finding("event", "schedule")];
    }
    return keyFindings(options, allowed, [], `on.${event}`);
  });
};

const EXPECTED_CI_PUSH_BRANCHES = ["master", "merge/**"];
const EXPECTED_SIGNATURES_PUSH_BRANCHES = ["**"];
const EXPECTED_MERGE_GATE_PUSH_BRANCHES = ["merge/**"];
const MERGE_GATE_PATH = ".github/workflows/merge-gate.yml";

const pushBranchSpec = (path, policy) => {
  if (path === ".github/workflows/ci.yml") {
    return {
      literal: EXPECTED_CI_PUSH_BRANCHES,
      configured: policy.ciPushBranches,
    };
  }
  if (path === ".github/workflows/signatures.yml") {
    return {
      literal: EXPECTED_SIGNATURES_PUSH_BRANCHES,
      configured: policy.signaturesPushBranches,
    };
  }
  if (path === MERGE_GATE_PATH) {
    return {
      literal: EXPECTED_MERGE_GATE_PUSH_BRANCHES,
      configured: policy.mergeGatePushBranches,
    };
  }
  return undefined;
};

const pushBranchMatches = (on, spec) =>
  isDeepStrictEqual(spec.configured, spec.literal) &&
  isDeepStrictEqual(on?.push?.branches, spec.configured);

const pushBranchFindings = (path, on, jobs, policy) => {
  const spec = pushBranchSpec(path, policy);
  if (spec === undefined) {
    return [];
  }
  const applies =
    path === ".github/workflows/ci.yml"
      ? "linux" in jobs || "macos" in jobs
      : path === MERGE_GATE_PATH
        ? "merge-gate" in jobs
        : "signatures" in jobs;
  return applies && !pushBranchMatches(on, spec)
    ? [finding("event", "push.branches")]
    : [];
};

const mergeGateEventFindings = (path, on) =>
  path === MERGE_GATE_PATH &&
  !(isObject(on) && isDeepStrictEqual(Object.keys(on), ["push"]))
    ? [finding("event", "merge-gate-push-only")]
    : [];

const repositoryPushBranchIssues = (path, workflow, policy) => {
  const spec = pushBranchSpec(path, policy);
  if (spec === undefined || !isObject(workflow)) {
    return [];
  }
  return [
    ...(pushBranchMatches(workflow.on, spec)
      ? []
      : [finding("event", "push.branches")]),
    ...mergeGateEventFindings(path, workflow.on),
  ];
};

const stepFindings = (job, runner, step, policy, toolSpec, x64ToolSpec) => {
  const where = `jobs.${job}.steps`;
  if (!isObject(step)) {
    return [finding("step-shape", job)];
  }
  const found = [
    ...keyFindings(step, policy.stepKeys, ["name"], where),
    ...("uses" in step === "run" in step ? [finding("step-shape", job)] : []),
    ...(step.if === undefined ||
    policy.conditions.includes(step.if) ||
    (step.if === "always()" &&
      policy.alwaysSteps.some(
        (allowed) =>
          allowed.job === job &&
          allowed.name === step.name &&
          allowed.run === step.run,
      ))
      ? []
      : [finding("condition", job)]),
    ...(step["timeout-minutes"] === undefined ||
    (job === "mutants" &&
      step.name === "mutants with sandboxed tests" &&
      step["timeout-minutes"] === 160) ||
    (job === "mutants-daily" &&
      step.name === "mutants with sandboxed tests" &&
      step["timeout-minutes"] === 330) ||
    (job === "daily-plan" &&
      step.name === "daily plan" &&
      step["timeout-minutes"] === 15) ||
    (job === "diff-mutants-plan" &&
      step.name === "diff mutants plan" &&
      step["timeout-minutes"] === 20) ||
    (job === "diff-mutants-linux" &&
      step.name === "diff mutants shard" &&
      step["timeout-minutes"] === 90) ||
    (job === "diff-mutants-macos" &&
      step.name === "diff mutants shard" &&
      step["timeout-minutes"] === 150)
      ? []
      : [finding("timeout", job)]),
    ...valueFindings(step.env, policy, job),
    ...Object.keys(isObject(step.env) ? step.env : {})
      .filter((name) => !policy.envNames.includes(name))
      .map(() => finding("environment", job)),
  ];
  if ("run" in step && !policy.commands.includes(step.run)) {
    found.push(finding("command", job));
  }
  if ("uses" in step) {
    const pinned = PINNED_ACTION.exec(String(step.uses));
    const action = pinned === null ? undefined : policy.actions[pinned[1]];
    if (action === undefined || action.sha !== pinned[2]) {
      found.push(finding("unlisted-action", step.uses));
    } else {
      const inputs = isObject(step.with) ? step.with : {};
      if (
        Object.entries(inputs).some(
          ([key, value]) =>
            !action.inputs.includes(key) ||
            (key !== "tool" &&
              !(policy.inputValues[key] ?? []).some((allowed) =>
                isDeepStrictEqual(allowed, value),
              )),
        )
      ) {
        found.push(finding("action-input", job));
      }
      if (
        pinned[1] === policy.checkout &&
        inputs["persist-credentials"] !== false
      ) {
        found.push(finding("checkout-credentials", job));
      }
      if (
        pinned[1] === policy.toolInstaller &&
        inputs.tool !== toolSpec &&
        !(runner === "ubuntu-24.04" && inputs.tool === x64ToolSpec)
      ) {
        found.push(finding("tool-versions", job));
      }
    }
  }
  return found;
};

const mutationStrategySpec = (path, name, policy) => {
  if (path === ".github/workflows/nightly.yml") {
    if (name === "mutants") {
      return { expected: policy.mutationStrategy, cap: 2 };
    }
    if (name === "mutants-daily") {
      return { expected: policy.dailyMutationStrategy, cap: 2 };
    }
  }
  if (path === ".github/workflows/ci.yml") {
    if (name === "diff-mutants-linux") {
      return { expected: policy.diffLinuxMutationStrategy, cap: 4 };
    }
    if (name === "diff-mutants-macos") {
      return { expected: policy.diffMacosMutationStrategy, cap: 1 };
    }
  }
  return undefined;
};

const mutationStrategyMatches = (path, name, strategy, policy) => {
  const spec = mutationStrategySpec(path, name, policy);
  if (spec === undefined) {
    return false;
  }
  const { expected, cap } = spec;
  const maximum = strategy?.["max-parallel"];
  return (
    isObject(strategy) &&
    isObject(expected) &&
    expected["max-parallel"] === cap &&
    Number.isInteger(maximum) &&
    maximum > 0 &&
    maximum <= cap &&
    isDeepStrictEqual({ ...strategy, "max-parallel": cap }, expected)
  );
};

const CI_PATH = ".github/workflows/ci.yml";

export const AGGREGATE_JOBS = [
  {
    path: MERGE_GATE_PATH,
    name: "merge-gate",
    parts: (jobs) =>
      Object.keys(jobs).filter((other) => other !== "merge-gate"),
  },
  {
    path: CI_PATH,
    name: "linux",
    parts: (jobs) =>
      Object.keys(jobs).filter((other) => other.startsWith("linux-")),
  },
];

const referencedNeeds = (condition) =>
  typeof condition === "string"
    ? [...condition.matchAll(/\bneeds\.([A-Za-z0-9_-]+)\./gu)].map(
        (match) => match[1],
      )
    : [];

const aggregateFor = (path, name) =>
  AGGREGATE_JOBS.find((entry) => entry.path === path && entry.name === name);

const aggregateFindings = (aggregate, job, jobs) => {
  const parts = aggregate.parts(jobs).sort();
  return job.if === "always()" &&
    Array.isArray(job.needs) &&
    parts.length > 0 &&
    isDeepStrictEqual([...job.needs].sort(), parts)
    ? []
    : [finding("needs", `${aggregate.name}-verdict`)];
};

const jobFindings = (path, name, job, jobs, policy, toolSpec, x64ToolSpec) => {
  if (!isObject(job)) {
    return [finding("missing-key", `jobs.${name}`)];
  }
  const expected = policy.jobPermissions[`${path}#${name}`];
  const timeout = job["timeout-minutes"];
  const isMutationJob = mutationStrategySpec(path, name, policy) !== undefined;
  const expectedJobConcurrency =
    policy.expected[path]?.jobs?.[name]?.concurrency;
  const isSerializedMacos =
    path === ".github/workflows/ci.yml" && name === "macos";
  const requireJobConcurrency =
    (path === ".github/workflows/nightly.yml" &&
      ["mutants", "mutants-daily"].includes(name) &&
      "mutants" in jobs &&
      "mutants-daily" in jobs) ||
    (path === ".github/workflows/ci.yml" &&
      (name === "diff-mutants-macos" || (name === "macos" && "linux" in jobs)));
  const allowedJobKeys = [
    ...policy.jobKeys,
    ...(isMutationJob ? ["strategy"] : []),
    ...((isMutationJob || isSerializedMacos) &&
    expectedJobConcurrency !== undefined &&
    isDeepStrictEqual(job.concurrency, expectedJobConcurrency)
      ? ["concurrency"]
      : []),
  ];
  return [
    ...keyFindings(job, allowedJobKeys, policy.requiredJobKeys, `jobs.${name}`),
    ...(requireJobConcurrency && !("concurrency" in job)
      ? [finding("missing-key", `jobs.${name}.concurrency`)]
      : []),
    ...(!isMutationJob ||
    mutationStrategyMatches(path, name, job.strategy, policy)
      ? []
      : [finding("strategy", name)]),
    ...(isDeepStrictEqual(job.permissions, expected)
      ? []
      : [finding("job-permissions", name)]),
    ...(policy.runners.includes(job["runs-on"])
      ? []
      : [finding("runner", name)]),
    ...(Number.isInteger(timeout) &&
    timeout > 0 &&
    timeout <=
      (path === ".github/workflows/nightly.yml" && name === "mutants-daily"
        ? 360
        : policy.maxTimeout)
      ? []
      : [finding("timeout", name)]),
    ...(job.needs === undefined ||
    (Array.isArray(job.needs) &&
      job.needs.every((other) => other !== name && other in jobs))
      ? []
      : [finding("needs", name)]),
    ...(referencedNeeds(job.if).every(
      (dependency) =>
        Array.isArray(job.needs) && job.needs.includes(dependency),
    )
      ? []
      : [finding("needs", name)]),
    ...(job.if === undefined ||
    policy.conditions.includes(job.if) ||
    job.if === policy.jobConditions?.[`${path}#${name}`] ||
    (job.if === "always()" && aggregateFor(path, name) !== undefined)
      ? []
      : [finding("condition", name)]),
    ...(aggregateFor(path, name) === undefined
      ? []
      : aggregateFindings(aggregateFor(path, name), job, jobs)),
    ...valueFindings(job.outputs, policy, name),
    ...cacheFindings(path, name, job),
    ...(Array.isArray(job.steps) ? job.steps : []).flatMap((step) =>
      stepFindings(name, job["runs-on"], step, policy, toolSpec, x64ToolSpec),
    ),
  ];
};

export const workflowFindings = (
  path,
  text,
  policy,
  toolSpec,
  x64ToolSpec = defaultX64ToolSpec,
) => {
  const parsed = (() => {
    try {
      return JSON.parse(text);
    } catch {
      return undefined;
    }
  })();
  if (
    !isObject(parsed) ||
    text !== `${JSON.stringify(parsed, undefined, 2)}\n`
  ) {
    return [finding("not-canonical-json")];
  }
  const jobs = isObject(parsed.jobs) ? parsed.jobs : {};
  const expectedConcurrency = policy.expected[path]?.concurrency;
  const allowedKeys =
    expectedConcurrency !== undefined &&
    isDeepStrictEqual(parsed.concurrency, expectedConcurrency)
      ? [...policy.topKeys, "concurrency"]
      : policy.topKeys;
  const requiredConcurrency =
    (path === ".github/workflows/ci.yml" &&
      "macos" in jobs &&
      "linux" in jobs) ||
    (path === MERGE_GATE_PATH && "merge-gate" in jobs);
  const found = [
    ...keyFindings(parsed, allowedKeys, policy.topKeys, "top"),
    ...(requiredConcurrency && !("concurrency" in parsed)
      ? [finding("missing-key", "top.concurrency")]
      : []),
    ...eventFindings(parsed.on, policy),
    ...pushBranchFindings(path, parsed.on, jobs, policy),
    ...mergeGateEventFindings(path, parsed.on),
    ...(isDeepStrictEqual(parsed.permissions, policy.permissions)
      ? []
      : [finding("permissions")]),
    ...Object.entries(jobs).flatMap(([name, job]) =>
      jobFindings(path, name, job, jobs, policy, toolSpec, x64ToolSpec),
    ),
    ...(SECRETS.test(text) ? [finding("secrets")] : []),
  ];
  return [...new Set(found)].sort();
};

const filesUnder = (root, relative) =>
  readdirSync(join(root, relative), { withFileTypes: true }).flatMap(
    (entry) => {
      const path = `${relative}/${entry.name}`;
      return entry.isDirectory() ? filesUnder(root, path) : [path];
    },
  );

const MACOS_SLOT_PREFIX = "macos-mutants-slot-";

const sharedMacosSlotFindings = (ci, nightly) => {
  if (!isObject(ci) || !isObject(nightly)) {
    return [];
  }
  const ciMacosSlot = ci.jobs?.macos?.concurrency;
  const ciMutantsSlot = ci.jobs?.["diff-mutants-macos"]?.concurrency;
  const weeklySlot = nightly.jobs?.mutants?.concurrency;
  const dailySlot = nightly.jobs?.["mutants-daily"]?.concurrency;
  const shared =
    isObject(ciMacosSlot) &&
    isObject(ciMutantsSlot) &&
    isObject(weeklySlot) &&
    isObject(dailySlot) &&
    isDeepStrictEqual(ciMacosSlot, ciMutantsSlot) &&
    isDeepStrictEqual(weeklySlot, dailySlot) &&
    ciMacosSlot.queue === "max" &&
    ciMacosSlot["cancel-in-progress"] === false &&
    typeof ciMacosSlot.group === "string" &&
    ciMacosSlot.group.startsWith(MACOS_SLOT_PREFIX) &&
    !ciMacosSlot.group.includes("${{") &&
    typeof weeklySlot.group === "string" &&
    weeklySlot.group.startsWith(MACOS_SLOT_PREFIX) &&
    !weeklySlot.group.includes("github.workflow");
  return shared
    ? []
    : [
        {
          path: ".github/workflows/ci.yml",
          rule: finding("strategy", "shared-macos-mutants-slot"),
        },
      ];
};

const readJsonOrUndefined = (filePath) => {
  try {
    return JSON.parse(readFileSync(filePath, "utf8"));
  } catch {
    return undefined;
  }
};

export const repositoryFindings = (root, policy, toolSpec) => {
  const files = Object.keys(policy.expected).sort();
  const present = existsSync(join(root, GITHUB_DIRECTORY))
    ? filesUnder(root, GITHUB_DIRECTORY).sort()
    : [];
  const ciPath = ".github/workflows/ci.yml";
  const nightlyPath = ".github/workflows/nightly.yml";
  const expectedSlotIssues = sharedMacosSlotFindings(
    policy.expected[ciPath],
    policy.expected[nightlyPath],
  );
  const diskSlotIssues =
    expectedSlotIssues.length === 0 &&
    present.includes(ciPath) &&
    present.includes(nightlyPath)
      ? sharedMacosSlotFindings(
          readJsonOrUndefined(join(root, ciPath)),
          readJsonOrUndefined(join(root, nightlyPath)),
        )
      : [];
  return [
    ...present
      .filter((path) => !files.includes(path))
      .map((path) => ({ path, rule: finding("unlisted-file") })),
    ...files
      .filter((path) => !present.includes(path))
      .map((path) => ({ path, rule: finding("missing-file") })),
    ...files
      .filter((path) => present.includes(path))
      .flatMap((path) => {
        const text = readFileSync(join(root, path), "utf8");
        const expected = `${JSON.stringify(policy.expected[path], undefined, 2)}\n`;
        return [
          ...new Set([
            ...workflowFindings(path, text, policy, toolSpec),
            ...repositoryPushBranchIssues(
              path,
              readJsonOrUndefined(join(root, path)),
              policy,
            ),
            ...workflowFindings(path, expected, policy, toolSpec).map(
              (rule) => `policy-expected:${rule}`,
            ),
            ...repositoryPushBranchIssues(
              path,
              policy.expected[path],
              policy,
            ).map((rule) => `policy-expected:${rule}`),
            ...(text === expected ? [] : [finding("expected")]),
          ]),
        ].map((rule) => ({ path, rule }));
      }),
    ...expectedSlotIssues,
    ...diskSlotIssues,
  ];
};

const repoRoot = resolve(
  fileURLToPath(import.meta.url),
  "..",
  "..",
  "..",
  "..",
);

const defaultX64ToolSpec = installActionX64MutantsSpec(readTools(repoRoot));

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const root = resolve(process.argv[2] ?? repoRoot);
  const found = repositoryFindings(
    root,
    readPolicy(repoRoot),
    installActionSpec(readTools(repoRoot)),
  );
  found.forEach((item) =>
    process.stdout.write(`FAIL ${item.path}: workflow:${item.rule}\n`),
  );
  process.stdout.write(`workflow-policy: ${found.length} failure(s)\n`);
  process.exitCode = found.length === 0 ? 0 : 1;
}
