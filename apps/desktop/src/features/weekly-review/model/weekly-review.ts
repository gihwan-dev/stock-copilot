import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  retryableRefetchMs,
  toScreenState,
  type RetryableRefetchMs,
  type ScreenSources,
  type ScreenState,
  type WeeklyReviewView,
} from "../../../shared/ipc";
import { queryKeys, screenKeys } from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export const useWeeklyReview = (
  load: ScreenSources["weeklyReview"],
): {
  readonly view: ScreenState<WeeklyReviewView>;
  readonly retry: () => void;
} => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.weeklyReview,
    queryFn: load,
    refetchInterval: (current): RetryableRefetchMs =>
      retryableRefetchMs(current.state.data),
  });
  return {
    view: toScreenState(query.data, (data) =>
      data.status === "empty" ? "empty" : "filled",
    ),
    retry: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: [queryKeys.weeklyReview],
      });
    },
  };
};
