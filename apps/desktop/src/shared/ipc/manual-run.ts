import type { Result } from "../lib";
import type { JobActivity } from "./job-activity-call";
import type { IpcFailure } from "./schema";

export type RunRequestState = "none" | "pending" | "failed";

export type ManualRunPhase = JobActivity | "requesting" | "request-failed";

type RunResult = "updated" | "skipped" | "failed";

type ManualRunAction = "run" | "cancel" | "busy";

export const manualRunPhase = (
  activity: JobActivity,
  request: RunRequestState,
): ManualRunPhase => {
  if (activity !== "idle" || request === "none") return activity;
  return request === "pending" ? "requesting" : "request-failed";
};

const waitingPhases: readonly (ManualRunPhase | RunResult)[] = [
  "waiting-busy",
  "waiting-limit",
  "waiting-unavailable",
];

const busyPhases: readonly (ManualRunPhase | RunResult)[] = [
  "queued",
  "running",
  "requesting",
];

export const manualRunAction = (
  phase: ManualRunPhase | RunResult,
): ManualRunAction => {
  if (waitingPhases.includes(phase)) return "cancel";
  return busyPhases.includes(phase) ? "busy" : "run";
};

export const runRequestState = <Target, Receipt>(
  mutation: {
    readonly status: "idle" | "pending" | "success" | "error";
    readonly variables: Target | undefined;
    readonly data: Result<Receipt, IpcFailure> | undefined;
  },
  target: Target,
): RunRequestState => {
  if (mutation.variables !== target) return "none";
  if (mutation.status === "pending") return "pending";
  return mutation.status === "error" || mutation.data?.kind === "err"
    ? "failed"
    : "none";
};
