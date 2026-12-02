import { expect, test } from "vitest";
import { parseUiEvent } from "./event-schema";
import {
  activityRefreshMs,
  settleJobActivity,
  settleManualRun,
} from "./job-activity-call";
import { wire } from "./schema";
import { responses } from "./testing/responses";

test("settleJobActivity keeps the activity and manual run marker per job", () => {
  const result = settleJobActivity({
    status: "ok",
    data: wire(responses.getJobActivity),
  });
  expect(result).toStrictEqual({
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
  { job: "x", activity: "idle", manual_run: "available" },
  { job: "estimates", activity: "paused", manual_run: "available" },
  { job: "estimates", activity: "idle", manual_run: "yes" },
  { job: "estimates", activity: "idle" },
])("settleJobActivity rejects an unknown row %o", (row) => {
  expect(
    settleJobActivity({ status: "ok", data: wire({ jobs: [row] }) }).kind,
  ).toBe("err");
});

test("settleManualRun keeps the receipt and rejects unknown outcomes", () => {
  expect(
    settleManualRun({ status: "ok", data: wire(responses.runDataJob) }),
  ).toStrictEqual({
    kind: "ok",
    value: { job: "estimates", outcome: "started" },
  });
  expect(
    settleManualRun({
      status: "ok",
      data: wire({ job: "estimates", outcome: "already-active" }),
    }),
  ).toStrictEqual({
    kind: "ok",
    value: { job: "estimates", outcome: "already-active" },
  });
  expect(
    settleManualRun({
      status: "ok",
      data: wire({ job: "estimates", outcome: "done" }),
    }).kind,
  ).toBe("err");
});

test("activity is polled quickly only while a job is queued or running", () => {
  expect(
    activityRefreshMs(
      settleJobActivity({
        status: "ok",
        data: wire(responses.getJobActivity),
      }),
    ),
  ).toBe(3000);
  expect(
    activityRefreshMs({
      kind: "ok",
      value: {
        jobs: [{ job: "estimates", activity: "idle", manualRun: "available" }],
      },
    }),
  ).toBe(60_000);
  expect(activityRefreshMs(undefined)).toBe(60_000);
  expect(
    activityRefreshMs({ kind: "err", error: { kind: "invalid-response" } }),
  ).toBe(60_000);
});

test("a job activity change refreshes the status screens", () => {
  expect(parseUiEvent("JobActivityChanged")).toStrictEqual({
    kind: "ok",
    value: { category: "status", kind: "JobActivityChanged" },
  });
  expect(parseUiEvent({ JobActivityChanged: "x" }).kind).toBe("err");
});
