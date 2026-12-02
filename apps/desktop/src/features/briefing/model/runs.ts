import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  activityRefreshMs,
  manualRunPhase,
  runRequestState,
  type ActivityRefreshMs,
  type BriefingKind,
  type DataJob,
  type JobActivityView,
  type JobRunClient,
  type ManualRun,
  type ManualRunPhase,
  type RunRequestState,
} from "../../../shared/ipc";
import { queryKeys } from "../../../shared/lib";
import { detach } from "../../../shared/platform";
import { briefingJob } from "./activity";

type BriefingRunState = {
  readonly phase: ManualRunPhase;
  readonly manualRun: ManualRun;
};

export type BriefingRun = {
  readonly state: BriefingRunState;
  readonly onRun: () => void;
  readonly onCancel: () => void;
};

export const briefingRunState = (
  view: JobActivityView | undefined,
  job: DataJob,
  request: RunRequestState,
): BriefingRunState => {
  const found = view?.jobs.find((row) => row.job === job);
  if (found === undefined) return { phase: "idle", manualRun: "unavailable" };
  return {
    phase: manualRunPhase(found.activity, request),
    manualRun: found.manualRun,
  };
};

export const useBriefingRuns = (
  client: JobRunClient,
): ((kind: BriefingKind) => BriefingRun) => {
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
  const request = useMutation({ mutationFn: client.run, onSettled: refresh });
  const cancellation = useMutation({
    mutationFn: client.cancel,
    onSettled: refresh,
  });
  const view = query.data?.kind === "ok" ? query.data.value : undefined;
  return (kind): BriefingRun => {
    const job = briefingJob(kind);
    return {
      state: briefingRunState(view, job, runRequestState(request, job)),
      onRun: (): void => {
        request.mutate(job);
      },
      onCancel: (): void => {
        cancellation.mutate(job);
      },
    };
  };
};
