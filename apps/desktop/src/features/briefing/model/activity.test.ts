import { expect, test } from "vitest";
import type { DataJob, JobActivityView } from "../../../shared/ipc";
import { briefingActivity } from "./activity";

const view = (
  job: DataJob,
  activity: "idle" | "queued" | "running",
): JobActivityView => ({
  jobs: [
    { job: "holdings", activity: "idle", manualRun: "unavailable" },
    { job, activity, manualRun: "available" },
  ],
});

test.each([
  "morning-briefing" as const,
  "closing-review" as const,
  "pre-us-market-check" as const,
])("a queued or running %s marks the briefing as updating", (job) => {
  expect(briefingActivity(view(job, "running"))).toBe("updating");
  expect(briefingActivity(view(job, "queued"))).toBe("updating");
  expect(briefingActivity(view(job, "idle"))).toBe("idle");
});

test("other jobs and a missing view leave the briefing idle", () => {
  expect(briefingActivity(view("estimates", "running"))).toBe("idle");
  expect(briefingActivity(undefined)).toBe("idle");
});
