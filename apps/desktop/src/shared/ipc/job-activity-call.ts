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

export type JobActivity =
  | "idle"
  | "queued"
  | "waiting-busy"
  | "waiting-limit"
  | "waiting-unavailable"
  | "running";

const jobActivities = [
  "idle",
  "queued",
  "waiting-busy",
  "waiting-limit",
  "waiting-unavailable",
  "running",
] as const satisfies readonly JobActivity[];

export type ManualRun = "available" | "unavailable";

type JobActivityRow = {
  readonly job: DataJob;
  readonly activity: JobActivity;
  readonly manualRun: ManualRun;
};

export type JobActivityView = {
  readonly jobs: readonly JobActivityRow[];
};

type ManualRunOutcome = "accepted" | "already-active";

export type ManualRunReceipt = {
  readonly job: DataJob;
  readonly outcome: ManualRunOutcome;
};

const jobActivitySchema = z
  .strictObject({
    jobs: z.array(
      z.strictObject({
        job: z.enum(dataJobs),
        activity: z.enum(jobActivities),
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
  outcome: z.enum(["accepted", "already-active"]),
});

type ManualCancelReceipt = {
  readonly job: DataJob;
  readonly outcome: "cancelled" | "not-waiting";
};

const manualCancelSchema = z.strictObject({
  job: z.enum(dataJobs),
  outcome: z.enum(["cancelled", "not-waiting"]),
});

const settleJobActivity = (
  outcome: WireOutcome,
): Result<JobActivityView, IpcFailure> =>
  settleWithSchema(outcome, jobActivitySchema);

const settleManualRun = (
  outcome: WireOutcome,
): Result<ManualRunReceipt, IpcFailure> =>
  settleWithSchema(outcome, manualRunSchema);

const getJobActivity = (): Promise<Result<JobActivityView, IpcFailure>> =>
  settleCall(commands.getJobActivity({ scope: "current" }), (outcome) =>
    settleJobActivity(wireOutcome(outcome)),
  );

const runDataJob = (
  job: DataJob,
): Promise<Result<ManualRunReceipt, IpcFailure>> =>
  settleCall(commands.runDataJob({ job }), (outcome) =>
    settleManualRun(wireOutcome(outcome)),
  );

const cancelDataJob = (
  job: DataJob,
): Promise<Result<ManualCancelReceipt, IpcFailure>> =>
  settleCall(commands.cancelDataJob({ job }), (outcome) =>
    settleWithSchema(wireOutcome(outcome), manualCancelSchema),
  );

const busyRefreshMs = 3000;
const idleRefreshMs = 0;

export type ActivityRefreshMs = typeof busyRefreshMs | typeof idleRefreshMs;

export const activityRefreshMs = (
  reply: Result<JobActivityView, IpcFailure> | undefined,
): ActivityRefreshMs => {
  if (reply === undefined) return idleRefreshMs;
  if (reply.kind === "err") return busyRefreshMs;
  return reply.value.jobs.some(
    (row) => row.activity === "queued" || row.activity === "running",
  )
    ? busyRefreshMs
    : idleRefreshMs;
};

export type JobRunClient = {
  readonly load: () => Promise<Result<JobActivityView, IpcFailure>>;
  readonly run: (job: DataJob) => Promise<Result<ManualRunReceipt, IpcFailure>>;
  readonly cancel: (
    job: DataJob,
  ) => Promise<Result<ManualCancelReceipt, IpcFailure>>;
};

export const coreJobRuns: JobRunClient = {
  load: getJobActivity,
  run: runDataJob,
  cancel: cancelDataJob,
};
