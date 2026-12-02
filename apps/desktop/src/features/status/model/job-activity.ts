import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  activityRefreshMs,
  type ActivityRefreshMs,
  type DataJob,
  type IpcFailure,
  type JobActivityView,
  type JobRunClient,
  type ManualRun,
  type ManualRunReceipt,
} from "../../../shared/ipc";
import { queryKeys, type Result } from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export type RunRequest =
  | { readonly kind: "none" }
  | { readonly kind: "pending"; readonly job: DataJob }
  | { readonly kind: "failed"; readonly job: DataJob };

export type JobRowActivity =
  "idle" | "queued" | "running" | "requesting" | "request-failed";

export type JobRowState = {
  readonly activity: JobRowActivity;
  readonly manualRun: ManualRun;
};

export type JobRunControl = {
  readonly stateOf: (job: DataJob) => JobRowState;
  readonly run: (job: DataJob) => void;
};

type ActivityReply = Result<JobActivityView, IpcFailure> | undefined;

const viewOf = (reply: ActivityReply): JobActivityView | undefined =>
  reply?.kind === "ok" ? reply.value : undefined;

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

export const useJobRuns = (client: JobRunClient): JobRunControl => {
  const queryClient = useQueryClient();
  const query = useQuery({
    queryKey: [...queryKeys.status, "activity"],
    queryFn: client.load,
    refetchInterval: (current): ActivityRefreshMs =>
      activityRefreshMs(current.state.data),
  });
  const mutation = useMutation({
    mutationFn: client.run,
    onSettled: (): void => {
      detach({
        kind: "invalidate-queries",
        client: queryClient,
        keys: [queryKeys.status],
      });
    },
  });
  const request = requestOf(mutation);
  const view = viewOf(query.data);
  return {
    stateOf: (job): JobRowState => rowState(job, view, request),
    run: (job): void => {
      mutation.mutate(job);
    },
  };
};
