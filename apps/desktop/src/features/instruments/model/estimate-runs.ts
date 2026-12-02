import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  estimateRefreshMs,
  type ActivityRefreshMs,
  runRequestState,
  type EstimateActivity,
  type EstimateActivityView,
  type EstimateRunClient,
  type ManualRun,
  type RunRequestState,
} from "../../../shared/ipc";
import { queryKeys, type EntityId } from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export type EstimatePhase =
  EstimateActivity | "idle" | "requesting" | "request-failed";

export type RowBadge = "none" | "running" | "waiting" | "failed";

const settled: readonly EstimatePhase[] = [
  "idle",
  "updated",
  "skipped",
  "failed",
];

export const estimatePhase = (
  view: EstimateActivityView | undefined,
  instrument: EntityId,
  request: RunRequestState,
): EstimatePhase => {
  const found =
    view?.instruments.find((row) => row.instrument === instrument)?.activity ??
    "idle";
  if (!settled.includes(found) || request === "none") return found;
  return request === "pending" ? "requesting" : "request-failed";
};

const badges = {
  idle: "none",
  updated: "none",
  skipped: "none",
  "request-failed": "none",
  requesting: "waiting",
  queued: "waiting",
  "waiting-busy": "waiting",
  "waiting-limit": "waiting",
  "waiting-unavailable": "waiting",
  running: "running",
  failed: "failed",
} as const satisfies Readonly<Record<EstimatePhase, RowBadge>>;

export const rowBadge = (phase: EstimatePhase): RowBadge => badges[phase];

export type EstimateRunControl = {
  readonly manualRun: ManualRun;
  readonly phaseOf: (instrument: EntityId) => EstimatePhase;
  readonly run: (instrument: EntityId) => void;
  readonly cancel: (instrument: EntityId) => void;
};

export const useEstimateRuns = (
  client: EstimateRunClient,
): EstimateRunControl => {
  const queryClient = useQueryClient();
  const query = useQuery({
    queryKey: [...queryKeys.status, "estimate-activity"],
    queryFn: client.load,
    refetchInterval: (current): ActivityRefreshMs =>
      estimateRefreshMs(current.state.data),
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
  return {
    manualRun: view?.manualRun ?? "unavailable",
    phaseOf: (instrument): EstimatePhase =>
      estimatePhase(view, instrument, runRequestState(request, instrument)),
    run: (instrument): void => {
      request.mutate(instrument);
    },
    cancel: (instrument): void => {
      cancellation.mutate(instrument);
    },
  };
};
