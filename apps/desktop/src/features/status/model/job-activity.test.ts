import { expect, test } from "vitest";
import type { JobActivityView } from "../../../shared/ipc";
import { requestOf, rowState, runAvailability } from "./job-activity";

const view: JobActivityView = {
  jobs: [
    { job: "holdings", activity: "idle", manualRun: "unavailable" },
    { job: "estimates", activity: "running", manualRun: "available" },
    { job: "morning-briefing", activity: "queued", manualRun: "available" },
    { job: "closing-review", activity: "idle", manualRun: "available" },
  ],
};

test("a row follows the core activity before any local request", () => {
  expect(rowState("estimates", view, { kind: "none" })).toStrictEqual({
    activity: "running",
    manualRun: "available",
  });
  expect(
    rowState("morning-briefing", view, {
      kind: "failed",
      job: "morning-briefing",
    }),
  ).toStrictEqual({ activity: "queued", manualRun: "available" });
  expect(rowState("holdings", view, { kind: "none" })).toStrictEqual({
    activity: "idle",
    manualRun: "unavailable",
  });
});

test("an idle row shows its own pending or failed request only", () => {
  expect(
    rowState("closing-review", view, {
      kind: "pending",
      job: "closing-review",
    }).activity,
  ).toBe("requesting");
  expect(
    rowState("closing-review", view, { kind: "failed", job: "closing-review" })
      .activity,
  ).toBe("request-failed");
  expect(
    rowState("closing-review", view, { kind: "pending", job: "estimates" })
      .activity,
  ).toBe("idle");
});

test("a job the core did not report cannot be run by hand", () => {
  expect(rowState("backup", view, { kind: "none" })).toStrictEqual({
    activity: "idle",
    manualRun: "unavailable",
  });
  expect(
    rowState("estimates", undefined, { kind: "pending", job: "estimates" }),
  ).toStrictEqual({ activity: "idle", manualRun: "unavailable" });
});

test.each([
  ["idle" as const, "enabled"],
  ["request-failed" as const, "enabled"],
  ["queued" as const, "disabled"],
  ["running" as const, "disabled"],
  ["requesting" as const, "disabled"],
])("the run button for a %s row is %s", (activity, expected) => {
  expect(runAvailability({ activity, manualRun: "available" })).toBe(expected);
});

test("a request is pending while sent and failed when the core refuses it", () => {
  expect(
    requestOf({ status: "idle", variables: undefined, data: undefined }),
  ).toStrictEqual({ kind: "none" });
  expect(
    requestOf({ status: "pending", variables: "estimates", data: undefined }),
  ).toStrictEqual({ kind: "pending", job: "estimates" });
  expect(
    requestOf({
      status: "success",
      variables: "estimates",
      data: { kind: "err", error: { kind: "invalid-response" } },
    }),
  ).toStrictEqual({ kind: "failed", job: "estimates" });
  expect(
    requestOf({ status: "error", variables: "estimates", data: undefined }),
  ).toStrictEqual({ kind: "failed", job: "estimates" });
  expect(
    requestOf({
      status: "success",
      variables: "estimates",
      data: {
        kind: "ok",
        value: { job: "estimates", outcome: "already-active" },
      },
    }),
  ).toStrictEqual({ kind: "none" });
});
