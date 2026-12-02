import type {
  DataJob,
  DataJobStatus,
  IpcFailure,
  JobActivity,
  JobActivityView,
  ManualRun,
  ManualRunReceipt,
} from "../../../shared/ipc";
import type { Result, Timestamp } from "../../../shared/lib";

export type RunAttempt = {
  readonly job: DataJob;
  readonly seenRun: Timestamp | undefined;
};

export type RunRequest =
  | { readonly kind: "none" }
  | { readonly kind: "pending"; readonly job: DataJob }
  | ({ readonly kind: "failed" } & RunAttempt);

type JobRowActivity = JobActivity | "requesting" | "request-failed";

export type JobRowState = {
  readonly activity: JobRowActivity;
  readonly manualRun: ManualRun;
};

export const attemptOf = (row: DataJobStatus): RunAttempt => ({
  job: row.job,
  seenRun: row.lastRun?.at,
});

const ownRequest = (
  row: DataJobStatus,
  request: RunRequest,
): "idle" | "requesting" | "request-failed" => {
  if (request.kind === "none" || request.job !== row.job) return "idle";
  if (request.kind === "pending") return "requesting";
  return request.seenRun === row.lastRun?.at ? "request-failed" : "idle";
};

export const rowState = (
  row: DataJobStatus,
  view: JobActivityView | undefined,
  request: RunRequest,
): JobRowState => {
  const found = view?.jobs.find((entry) => entry.job === row.job);
  if (found === undefined)
    return { activity: "idle", manualRun: "unavailable" };
  return {
    activity:
      found.activity === "idle" ? ownRequest(row, request) : found.activity,
    manualRun: found.manualRun,
  };
};

export const runAvailability = (state: JobRowState): "enabled" | "disabled" =>
  state.activity === "idle" || state.activity === "request-failed"
    ? "enabled"
    : "disabled";

const waitingActivities: readonly JobRowActivity[] = [
  "waiting-busy",
  "waiting-limit",
  "waiting-unavailable",
];

export const rowAction = (state: JobRowState): "run" | "cancel" =>
  waitingActivities.includes(state.activity) ? "cancel" : "run";

export const requestOf = (mutation: {
  readonly status: "idle" | "pending" | "success" | "error";
  readonly variables: RunAttempt | undefined;
  readonly data: Result<ManualRunReceipt, IpcFailure> | undefined;
}): RunRequest => {
  if (mutation.variables === undefined) return { kind: "none" };
  if (mutation.status === "pending")
    return { kind: "pending", job: mutation.variables.job };
  return mutation.status === "error" || mutation.data?.kind === "err"
    ? { kind: "failed", ...mutation.variables }
    : { kind: "none" };
};
