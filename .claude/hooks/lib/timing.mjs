import { appendFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { performance } from "node:perf_hooks";
import { stateDirectory } from "./state.mjs";

export const TIMING_VARIABLE = "STOCK_COPILOT_HOOK_TIMING";
export const TIMING_FILE = "hook-timing.jsonl";
export const SLOW_HOOK_MS = 2000;

const TIMING_MODE = Object.freeze({ all: "all", off: "off" });

const steps = [];

const elapsed = (start) => Math.round(performance.now() - start);

export const STEP_KIND = Object.freeze({ child: "child" });

export const timed = (label, work, kind = undefined) => {
  const start = performance.now();
  try {
    return work();
  } finally {
    steps.push(
      kind === undefined
        ? { label, ms: elapsed(start) }
        : { label, ms: elapsed(start), kind },
    );
  }
};

export const timedChild = (label, work) => timed(label, work, STEP_KIND.child);

const childSteps = () => steps.filter((step) => step.kind === STEP_KIND.child);

const timingRecord = (hook, totalMs) => ({
  at: new Date().toISOString(),
  hook,
  pid: process.pid,
  totalMs,
  bootMs: Math.round(performance.nodeTiming.bootstrapComplete),
  children: childSteps().length,
  childMs: childSteps().reduce((sum, step) => sum + step.ms, 0),
  steps: steps.map((step) => ({ ...step })),
});

export const shouldRecord = (totalMs, environment = process.env) => {
  const mode = environment[TIMING_VARIABLE];
  if (mode === TIMING_MODE.off) {
    return false;
  }
  return mode === TIMING_MODE.all || totalMs >= SLOW_HOOK_MS;
};

export const recordTiming = (hook, environment = process.env) => {
  const totalMs = Math.round(performance.now());
  if (!shouldRecord(totalMs, environment)) {
    return;
  }
  try {
    const directory = stateDirectory(environment);
    mkdirSync(directory, { recursive: true, mode: 0o700 });
    appendFileSync(
      join(directory, TIMING_FILE),
      `${JSON.stringify(timingRecord(hook, totalMs))}\n`,
      { mode: 0o600 },
    );
  } catch {
    return;
  }
};
