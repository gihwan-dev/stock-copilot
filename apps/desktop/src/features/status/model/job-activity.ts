import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  activityRefreshMs,
  type ActivityRefreshMs,
  type DataJobStatus,
  type IpcFailure,
  type JobRunClient,
  type ManualRunReceipt,
} from "../../../shared/ipc";
import { queryKeys, type Result } from "../../../shared/lib";
import { detach } from "../../../shared/platform";
import {
  attemptOf,
  requestOf,
  rowState,
  type JobRowState,
  type RunAttempt,
} from "./job-rows";

export type JobRunControl = {
  readonly stateOf: (row: DataJobStatus) => JobRowState;
  readonly run: (row: DataJobStatus) => void;
  readonly cancel: (row: DataJobStatus) => void;
};

export const useJobRuns = (client: JobRunClient): JobRunControl => {
  const queryClient = useQueryClient();
  const query = useQuery({
    queryKey: [...queryKeys.status, "activity"],
    queryFn: client.load,
    refetchInterval: (current): ActivityRefreshMs =>
      activityRefreshMs(current.state.data),
  });
  const refresh = (): void => {
    detach({
      kind: "invalidate-queries",
      client: queryClient,
      keys: [queryKeys.status],
    });
  };
  const cancellation = useMutation({
    mutationFn: client.cancel,
    onSettled: refresh,
  });
  const mutation = useMutation({
    mutationFn: (
      attempt: RunAttempt,
    ): Promise<Result<ManualRunReceipt, IpcFailure>> => client.run(attempt.job),
    onSettled: refresh,
  });
  const request = requestOf(mutation);
  const view = query.data?.kind === "ok" ? query.data.value : undefined;
  return {
    stateOf: (row): JobRowState => rowState(row, view, request),
    run: (row): void => {
      mutation.mutate(attemptOf(row));
    },
    cancel: (row): void => {
      cancellation.mutate(row.job);
    },
  };
};
