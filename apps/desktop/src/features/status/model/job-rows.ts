import type {
  DataJob,
  IpcFailure,
  JobActivityView,
  ManualRun,
  ManualRunReceipt,
} from "../../../shared/ipc";
import type { Result } from "../../../shared/lib";

export type RunRequest =
  | { readonly kind: "none" }
  | { readonly kind: "pending"; readonly job: DataJob }
  | { readonly kind: "failed"; readonly job: DataJob };

type JobRowActivity =
  "idle" | "queued" | "running" | "requesting" | "request-failed";

export type JobRowState = {
  readonly activity: JobRowActivity;
  readonly manualRun: ManualRun;
};

export const rowState = (
  job: DataJob,
  view: JobActivityView | undefined,
  request: RunRequest,
): JobRowState => {
  const row = view?.jobs.find((entry) => entry.job === job);
  if (row === undefined) return { activity: "idle", manualRun: "unavailable" };
  if (row.activity !== "idle")
    return { activity: row.activity, manualRun: row.manualRun };
  if (request.kind === "none" || request.job !== job)
    return { activity: "idle", manualRun: row.manualRun };
  return {
    activity: request.kind === "pending" ? "requesting" : "request-failed",
    manualRun: row.manualRun,
  };
};

export const runAvailability = (state: JobRowState): "enabled" | "disabled" =>
  state.activity === "idle" || state.activity === "request-failed"
    ? "enabled"
    : "disabled";

export const requestOf = (mutation: {
  readonly status: "idle" | "pending" | "success" | "error";
  readonly variables: DataJob | undefined;
  readonly data: Result<ManualRunReceipt, IpcFailure> | undefined;
}): RunRequest => {
  if (mutation.variables === undefined) return { kind: "none" };
  if (mutation.status === "pending")
    return { kind: "pending", job: mutation.variables };
  return mutation.status === "error" || mutation.data?.kind === "err"
    ? { kind: "failed", job: mutation.variables }
    : { kind: "none" };
};
