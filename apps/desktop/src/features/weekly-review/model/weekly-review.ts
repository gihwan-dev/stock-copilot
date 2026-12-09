import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  retryRefetchPhase,
  retryableRefetchMs,
  toScreenState,
  type IpcFailure,
  type RetryableRefetchMs,
  type ScreenSources,
  type ScreenState,
  type WeeklyReviewView,
} from "../../../shared/ipc";
import { queryKeys, screenKeys, type Result } from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export type WeeklyReviewRefetchPhase = "idle" | "fetching";

const calmRefreshMs = 300_000;

const weeklyReviewRefetchMs = (
  reply: Result<WeeklyReviewView, IpcFailure> | undefined,
): RetryableRefetchMs | typeof calmRefreshMs => {
  const retry = retryableRefetchMs(reply);
  return retry === 0 ? calmRefreshMs : retry;
};

export const useWeeklyReview = (
  load: ScreenSources["weeklyReview"],
): {
  readonly view: ScreenState<WeeklyReviewView>;
  readonly phase: WeeklyReviewRefetchPhase;
  readonly retry: () => void;
} => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.weeklyReview,
    queryFn: load,
    refetchInterval: (current) => weeklyReviewRefetchMs(current.state.data),
  });
  return {
    view: toScreenState(query.data, (data) =>
      data.status === "empty" ? "empty" : "filled",
    ),
    phase: retryRefetchPhase(query.fetchStatus, query.data),
    retry: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: [queryKeys.weeklyReview],
      });
    },
  };
};
