import { afterEach, beforeEach, expect, test } from "vitest";
import { parseUiEvent } from "./event-schema";
import { activityRefreshMs, coreJobRuns } from "./job-activity-call";
import {
  answerJobCommandsFromRecords,
  answerJobCommandsMalformed,
  answerJobCommandsWaiting,
  installCommandWindow,
  refuseJobCommands,
  resetCommands,
} from "./testing/fakes";

beforeEach(installCommandWindow);
afterEach(resetCommands);

test("the recorded activity keeps the state and manual run marker per job", async () => {
  answerJobCommandsFromRecords();
  await expect(coreJobRuns.load()).resolves.toStrictEqual({
    kind: "ok",
    value: {
      jobs: [
        { job: "holdings", activity: "idle", manualRun: "unavailable" },
        { job: "estimates", activity: "running", manualRun: "available" },
        { job: "morning-briefing", activity: "queued", manualRun: "available" },
        {
          job: "pre-us-market-check",
          activity: "idle",
          manualRun: "available",
        },
      ],
    },
  });
});

test.each([
  "unknown-job" as const,
  "unknown-activity" as const,
  "unknown-manual-run" as const,
  "missing-manual-run" as const,
])("an activity reply with %s is refused", async (kind) => {
  answerJobCommandsMalformed(kind);
  await expect(coreJobRuns.load()).resolves.toStrictEqual({
    kind: "err",
    error: { kind: "invalid-response" },
  });
});

test("a manual run returns its receipt and refuses unknown outcomes", async () => {
  answerJobCommandsFromRecords();
  await expect(coreJobRuns.run("estimates")).resolves.toStrictEqual({
    kind: "ok",
    value: { job: "estimates", outcome: "accepted" },
  });
  answerJobCommandsMalformed("unknown-outcome");
  await expect(coreJobRuns.run("estimates")).resolves.toStrictEqual({
    kind: "err",
    error: { kind: "invalid-response" },
  });
});

test("a manual run the core refuses becomes a typed command failure", async () => {
  refuseJobCommands();
  await expect(coreJobRuns.run("holdings")).resolves.toStrictEqual({
    kind: "err",
    error: { kind: "command", error: { kind: "user-fixable" } },
  });
});

test("activity is polled while a job is queued, running, or recovering from an IPC error", () => {
  expect(
    activityRefreshMs({
      kind: "ok",
      value: {
        jobs: [
          { job: "holdings", activity: "idle", manualRun: "unavailable" },
          { job: "estimates", activity: "queued", manualRun: "available" },
        ],
      },
    }),
  ).toBe(3000);
  expect(
    activityRefreshMs({
      kind: "ok",
      value: {
        jobs: [{ job: "estimates", activity: "idle", manualRun: "available" }],
      },
    }),
  ).toBe(0);
  expect(activityRefreshMs(undefined)).toBe(0);
  expect(
    activityRefreshMs({
      kind: "ok",
      value: {
        jobs: [
          {
            job: "estimates",
            activity: "waiting-limit",
            manualRun: "available",
          },
        ],
      },
    }),
  ).toBe(0);
  expect(
    activityRefreshMs({ kind: "err", error: { kind: "invalid-response" } }),
  ).toBe(3000);
  expect(activityRefreshMs({ kind: "err", error: { kind: "timeout" } })).toBe(
    3000,
  );
});

test("a job activity change is its own event category", () => {
  expect(parseUiEvent("JobActivityChanged")).toStrictEqual({
    kind: "ok",
    value: { category: "jobs", kind: "JobActivityChanged" },
  });
  expect(parseUiEvent({ JobActivityChanged: "x" }).kind).toBe("err");
});

test.each([
  "waiting-busy" as const,
  "waiting-limit" as const,
  "waiting-unavailable" as const,
])("a held manual run arrives as %s", async (activity) => {
  answerJobCommandsWaiting(activity);
  await expect(coreJobRuns.load()).resolves.toStrictEqual({
    kind: "ok",
    value: {
      jobs: [{ job: "estimates", activity, manualRun: "available" }],
    },
  });
});

test("cancelling a waiting run returns its receipt and refuses unknown outcomes", async () => {
  answerJobCommandsFromRecords();
  await expect(coreJobRuns.cancel("estimates")).resolves.toStrictEqual({
    kind: "ok",
    value: { job: "estimates", outcome: "cancelled" },
  });
  answerJobCommandsMalformed("unknown-cancel-outcome");
  await expect(coreJobRuns.cancel("estimates")).resolves.toStrictEqual({
    kind: "err",
    error: { kind: "invalid-response" },
  });
});
