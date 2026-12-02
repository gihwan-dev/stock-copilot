import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  activityRefreshMs,
  type ActivityRefreshMs,
  type DataJob,
  type JobRunClient,
} from "../../../shared/ipc";
import { queryKeys } from "../../../shared/lib";
import { detach } from "../../../shared/platform";
import { requestOf, rowState, type JobRowState } from "./job-rows";

export type JobRunControl = {
  readonly stateOf: (job: DataJob) => JobRowState;
  readonly run: (job: DataJob) => void;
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
  const view = query.data?.kind === "ok" ? query.data.value : undefined;
  return {
    stateOf: (job): JobRowState => rowState(job, view, request),
    run: (job): void => {
      mutation.mutate(job);
    },
  };
};
