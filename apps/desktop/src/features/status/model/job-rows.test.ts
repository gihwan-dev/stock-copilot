import { expect, test } from "vitest";
import type {
  DataJob,
  DataJobStatus,
  JobActivityView,
} from "../../../shared/ipc";
import { parseTimestamp, type Timestamp } from "../../../shared/lib";
import {
  attemptOf,
  requestOf,
  rowAction,
  rowState,
  runAvailability,
} from "./job-rows";

const view: JobActivityView = {
  jobs: [
    { job: "holdings", activity: "idle", manualRun: "unavailable" },
    { job: "estimates", activity: "running", manualRun: "available" },
    { job: "morning-briefing", activity: "queued", manualRun: "available" },
    { job: "closing-review", activity: "idle", manualRun: "available" },
    {
      job: "pre-us-market-check",
      activity: "waiting-busy",
      manualRun: "available",
    },
  ],
};

const at = (
  text: "2026-11-25T08:20:00+09:00" | "2026-11-25T15:50:00+09:00",
): Timestamp => {
  const parsed = parseTimestamp(text);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

const early = at("2026-11-25T08:20:00+09:00");
const late = at("2026-11-25T15:50:00+09:00");

const row = (job: DataJob, lastRun?: Timestamp): DataJobStatus => ({
  job,
  lastSuccess: undefined,
  nextRun: undefined,
  lastRun:
    lastRun === undefined ? undefined : { at: lastRun, outcome: "succeeded" },
});

test("a row follows the core activity before any local request", () => {
  expect(rowState(row("estimates"), view, { kind: "none" })).toStrictEqual({
    activity: "running",
    manualRun: "available",
  });
  expect(
    rowState(row("morning-briefing"), view, {
      kind: "failed",
      job: "morning-briefing",
      seenRun: undefined,
    }),
  ).toStrictEqual({ activity: "queued", manualRun: "available" });
  expect(
    rowState(row("pre-us-market-check"), view, { kind: "none" }),
  ).toStrictEqual({ activity: "waiting-busy", manualRun: "available" });
  expect(rowState(row("holdings"), view, { kind: "none" })).toStrictEqual({
    activity: "idle",
    manualRun: "unavailable",
  });
});

test("an idle row shows its own pending or failed request only", () => {
  expect(
    rowState(row("closing-review"), view, {
      kind: "pending",
      job: "closing-review",
    }).activity,
  ).toBe("requesting");
  expect(
    rowState(row("closing-review"), view, {
      kind: "failed",
      job: "closing-review",
      seenRun: undefined,
    }).activity,
  ).toBe("request-failed");
  expect(
    rowState(row("closing-review"), view, {
      kind: "pending",
      job: "estimates",
    }).activity,
  ).toBe("idle");
});

test("a failed request stops showing once the job has a newer run", () => {
  const failed = {
    kind: "failed",
    job: "closing-review",
    seenRun: early,
  } as const;
  expect(rowState(row("closing-review", early), view, failed).activity).toBe(
    "request-failed",
  );
  expect(rowState(row("closing-review", late), view, failed).activity).toBe(
    "idle",
  );
  expect(
    rowState(row("closing-review", early), view, {
      kind: "failed",
      job: "closing-review",
      seenRun: undefined,
    }).activity,
  ).toBe("idle");
});

test("an attempt remembers the last run the row showed when it was made", () => {
  expect(attemptOf(row("estimates", early))).toStrictEqual({
    job: "estimates",
    seenRun: early,
  });
  expect(attemptOf(row("estimates"))).toStrictEqual({
    job: "estimates",
    seenRun: undefined,
  });
});

test("a job the core did not report cannot be run by hand", () => {
  expect(rowState(row("backup"), view, { kind: "none" })).toStrictEqual({
    activity: "idle",
    manualRun: "unavailable",
  });
  expect(
    rowState(row("estimates"), undefined, {
      kind: "pending",
      job: "estimates",
    }),
  ).toStrictEqual({ activity: "idle", manualRun: "unavailable" });
});

test.each([
  ["idle" as const, "enabled"],
  ["request-failed" as const, "enabled"],
  ["queued" as const, "disabled"],
  ["running" as const, "disabled"],
  ["requesting" as const, "disabled"],
  ["waiting-busy" as const, "disabled"],
  ["waiting-limit" as const, "disabled"],
  ["waiting-unavailable" as const, "disabled"],
])("the run button for a %s row is %s", (activity, expected) => {
  expect(runAvailability({ activity, manualRun: "available" })).toBe(expected);
});

test("a request is pending while sent and failed when the core refuses it", () => {
  const attempt = { job: "estimates", seenRun: early } as const;
  expect(
    requestOf({ status: "idle", variables: undefined, data: undefined }),
  ).toStrictEqual({ kind: "none" });
  expect(
    requestOf({ status: "pending", variables: attempt, data: undefined }),
  ).toStrictEqual({ kind: "pending", job: "estimates" });
  expect(
    requestOf({
      status: "success",
      variables: attempt,
      data: { kind: "err", error: { kind: "invalid-response" } },
    }),
  ).toStrictEqual({ kind: "failed", job: "estimates", seenRun: early });
  expect(
    requestOf({ status: "error", variables: attempt, data: undefined }),
  ).toStrictEqual({ kind: "failed", job: "estimates", seenRun: early });
  expect(
    requestOf({
      status: "success",
      variables: attempt,
      data: {
        kind: "ok",
        value: { job: "estimates", outcome: "already-active" },
      },
    }),
  ).toStrictEqual({ kind: "none" });
});

test.each([
  ["idle" as const, "run"],
  ["queued" as const, "run"],
  ["running" as const, "run"],
  ["requesting" as const, "run"],
  ["request-failed" as const, "run"],
  ["waiting-busy" as const, "cancel"],
  ["waiting-limit" as const, "cancel"],
  ["waiting-unavailable" as const, "cancel"],
])("a %s row offers to %s", (activity, expected) => {
  expect(rowAction({ activity, manualRun: "available" })).toBe(expected);
});
