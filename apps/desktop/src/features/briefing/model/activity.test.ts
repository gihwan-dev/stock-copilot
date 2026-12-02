import { expect, test } from "vitest";
import type {
  DataJob,
  JobActivity,
  JobActivityView,
} from "../../../shared/ipc";
import { briefingActivity } from "./activity";

const view = (job: DataJob, activity: JobActivity): JobActivityView => ({
  jobs: [
    { job: "holdings", activity: "idle", manualRun: "unavailable" },
    { job, activity, manualRun: "available" },
  ],
});

test.each([
  ["morning", "morning-briefing"] as const,
  ["closing-review", "closing-review"] as const,
  ["pre-us-market", "pre-us-market-check"] as const,
])("a %s card is updating only while %s is queued or running", (kind, job) => {
  expect(briefingActivity(view(job, "running"), kind)).toBe("updating");
  expect(briefingActivity(view(job, "queued"), kind)).toBe("updating");
  expect(briefingActivity(view(job, "idle"), kind)).toBe("idle");
  expect(briefingActivity(view(job, "waiting-limit"), kind)).toBe("idle");
});

test("a card stays idle while a different kind of briefing is made", () => {
  const preUs = view("pre-us-market-check", "running");
  expect(briefingActivity(preUs, "morning")).toBe("idle");
  expect(briefingActivity(preUs, "closing-review")).toBe("idle");
  expect(briefingActivity(preUs, "pre-us-market")).toBe("updating");
});

test("a card without a briefing yet follows any briefing job", () => {
  expect(briefingActivity(view("closing-review", "queued"), "any")).toBe(
    "updating",
  );
  expect(briefingActivity(view("estimates", "running"), "any")).toBe("idle");
});

test("other jobs and a missing view leave the briefing idle", () => {
  expect(briefingActivity(view("estimates", "running"), "morning")).toBe(
    "idle",
  );
  expect(briefingActivity(undefined, "any")).toBe("idle");
});
