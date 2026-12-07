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

export const timed = (label, work) => {
  const start = performance.now();
  try {
    return work();
  } finally {
    steps.push({ label, ms: elapsed(start) });
  }
};

const timingRecord = (hook, totalMs) => ({
  at: new Date().toISOString(),
  hook,
  pid: process.pid,
  totalMs,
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
