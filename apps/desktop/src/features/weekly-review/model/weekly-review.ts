import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  getLiveTelemetry,
  retryRefetchPhase,
  retryableRefetchMs,
  toScreenState,
  weeklyReviewActivity,
  type IpcFailure,
  type LiveTelemetryView,
  type RetryableRefetchMs,
  type ScreenSources,
  type ScreenState,
  type WeeklyReviewView,
} from "../../../shared/ipc";
import { queryKeys, screenKeys, type Result } from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export type WeeklyReviewRefetchPhase = "idle" | "fetching";

export const useWeeklyReviewActivity = (): ReturnType<
  typeof weeklyReviewActivity
> => {
  const telemetry = useQuery<Result<LiveTelemetryView, IpcFailure>>({
    queryKey: queryKeys.liveTelemetry,
    queryFn: getLiveTelemetry,
    enabled: false,
  });
  return weeklyReviewActivity(telemetry.data);
};

export const useWeeklyReview = (
  load: ScreenSources["weeklyReview"],
): {
  readonly view: ScreenState<WeeklyReviewView>;
  readonly phase: WeeklyReviewRefetchPhase;
  readonly task: ReturnType<typeof useWeeklyReviewActivity>;
  readonly retry: () => void;
} => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.weeklyReview,
    queryFn: load,
    refetchInterval: (current): RetryableRefetchMs =>
      retryableRefetchMs(current.state.data),
  });
  const taskRunning = useWeeklyReviewActivity();
  const retryPhase = retryRefetchPhase(query.fetchStatus, query.data);
  return {
    view: toScreenState(query.data, (data) =>
      data.status === "empty" ? "empty" : "filled",
    ),
    phase:
      taskRunning === "running" || retryPhase === "fetching"
        ? "fetching"
        : "idle",
    task: taskRunning,
    retry: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: [queryKeys.weeklyReview],
      });
    },
  };
};
