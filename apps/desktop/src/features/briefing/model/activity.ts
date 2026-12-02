import type { DataJob, JobActivityView } from "../../../shared/ipc";

export type BriefingActivity = "idle" | "updating";

const briefingJobs: readonly DataJob[] = [
  "morning-briefing",
  "closing-review",
  "pre-us-market-check",
];

export const briefingActivity = (
  view: JobActivityView | undefined,
): BriefingActivity =>
  view?.jobs.some(
    (row) => briefingJobs.includes(row.job) && row.activity !== "idle",
  ) === true
    ? "updating"
    : "idle";
