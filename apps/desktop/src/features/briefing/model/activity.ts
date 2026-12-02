import type {
  BriefingKind,
  DataJob,
  JobActivityView,
} from "../../../shared/ipc";

export type BriefingActivity = "idle" | "updating";

const jobOfKind = {
  morning: "morning-briefing",
  "closing-review": "closing-review",
  "pre-us-market": "pre-us-market-check",
} as const satisfies Readonly<Record<BriefingKind, DataJob>>;

const briefingJobs: readonly DataJob[] = Object.values(jobOfKind);

export const briefingJob = (kind: BriefingKind): DataJob => jobOfKind[kind];

export type ActivityScope = BriefingKind | "any";

export const briefingActivity = (
  view: JobActivityView | undefined,
  scope: ActivityScope,
): BriefingActivity => {
  const jobs = scope === "any" ? briefingJobs : [jobOfKind[scope]];
  return view?.jobs.some(
    (row) =>
      jobs.includes(row.job) &&
      (row.activity === "queued" || row.activity === "running"),
  ) === true
    ? "updating"
    : "idle";
};
