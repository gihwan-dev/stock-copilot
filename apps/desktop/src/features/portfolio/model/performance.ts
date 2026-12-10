import { useIsFetching, useQuery } from "@tanstack/react-query";
import {
  getPerformance,
  type IpcFailure,
  type PerformanceView,
} from "../../../shared/ipc";
import { queryKeys, type Result } from "../../../shared/lib";
import { performanceRefetchMs, progressOf } from "./refetch";

type PerformanceReply = Result<PerformanceView, IpcFailure>;

export type PerformanceActivity = "idle" | "fetching" | "calculating";

const performanceKey = [...queryKeys.portfolio, "performance"] as const;

export const usePerformance = (): PerformanceReply | undefined =>
  useQuery({
    queryKey: performanceKey,
    queryFn: getPerformance,
    refetchInterval: performanceRefetchMs,
  }).data;

export const usePerformanceActivity = (): PerformanceActivity => {
  const observed = useQuery({
    queryKey: performanceKey,
    queryFn: getPerformance,
    enabled: false,
  });
  const fetching = useIsFetching({ queryKey: performanceKey }) > 0;
  const progress = progressOf(observed.data);
  if (progress === "calculating") return "calculating";
  return fetching && progress === "settled" ? "fetching" : "idle";
};
