import { z } from "zod";
import type { Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import { dataJobs, type DataJob } from "./data-status-call";
import {
  settleWithSchema,
  wireOutcome,
  type IpcFailure,
  type WireOutcome,
} from "./schema";

export type JobActivity = "idle" | "queued" | "running";

export type ManualRun = "available" | "unavailable";

export type JobActivityRow = {
  readonly job: DataJob;
  readonly activity: JobActivity;
  readonly manualRun: ManualRun;
};

export type JobActivityView = {
  readonly jobs: readonly JobActivityRow[];
};

export type ManualRunOutcome = "started" | "already-active";

export type ManualRunReceipt = {
  readonly job: DataJob;
  readonly outcome: ManualRunOutcome;
};

const jobActivitySchema = z
  .strictObject({
    jobs: z.array(
      z.strictObject({
        job: z.enum(dataJobs),
        activity: z.enum(["idle", "queued", "running"]),
        manual_run: z.enum(["available", "unavailable"]),
      }),
    ),
  })
  .transform((raw): JobActivityView => ({
    jobs: raw.jobs.map((row): JobActivityRow => ({
      job: row.job,
      activity: row.activity,
      manualRun: row.manual_run,
    })),
  }));

const manualRunSchema = z.strictObject({
  job: z.enum(dataJobs),
  outcome: z.enum(["started", "already-active"]),
});

export const settleJobActivity = (
  outcome: WireOutcome,
): Result<JobActivityView, IpcFailure> =>
  settleWithSchema(outcome, jobActivitySchema);

export const settleManualRun = (
  outcome: WireOutcome,
): Result<ManualRunReceipt, IpcFailure> =>
  settleWithSchema(outcome, manualRunSchema);

export const getJobActivity = (): Promise<
  Result<JobActivityView, IpcFailure>
> =>
  settleCall(commands.getJobActivity({ scope: "current" }), (outcome) =>
    settleJobActivity(wireOutcome(outcome)),
  );

export const runDataJob = (
  job: DataJob,
): Promise<Result<ManualRunReceipt, IpcFailure>> =>
  settleCall(commands.runDataJob({ job }), (outcome) =>
    settleManualRun(wireOutcome(outcome)),
  );

const busyRefreshMs = 3000;
const idleRefreshMs = 60_000;

export type ActivityRefreshMs = typeof busyRefreshMs | typeof idleRefreshMs;

export const activityRefreshMs = (
  reply: Result<JobActivityView, IpcFailure> | undefined,
): ActivityRefreshMs =>
  reply?.kind === "ok" &&
  reply.value.jobs.some((row) => row.activity !== "idle")
    ? busyRefreshMs
    : idleRefreshMs;

export type JobRunClient = {
  readonly load: () => Promise<Result<JobActivityView, IpcFailure>>;
  readonly run: (job: DataJob) => Promise<Result<ManualRunReceipt, IpcFailure>>;
};

export const coreJobRuns: JobRunClient = {
  load: getJobActivity,
  run: runDataJob,
};
