import { useIsFetching, useQuery } from "@tanstack/react-query";
import {
  getPerformance,
  type IpcFailure,
  type PerformanceView,
} from "../../../shared/ipc";
import { queryKeys, type Result } from "../../../shared/lib";
import { pacedRefetchMs, type PacedRefetchMs } from "../../../shared/platform";

type PerformanceReply = Result<PerformanceView, IpcFailure>;

type PerformanceProgress = "calculating" | "waiting" | "settled";

export type PerformanceActivity = "idle" | "fetching" | "calculating";

const performanceKey = [...queryKeys.portfolio, "performance"] as const;

const pollMs = {
  calculating: 2_000,
  waiting: 10_000,
  settled: 0,
} as const;

const settledPollMs = 600_000;

const progressOf = (
  reply: PerformanceReply | undefined,
): PerformanceProgress => {
  if (reply?.kind !== "ok") return "settled";
  if (reply.value.lines.some((line) => line.status === "calculating"))
    return "calculating";
  if (reply.value.lines.some((line) => line.status === "waiting"))
    return "waiting";
  return "settled";
};

const orSettled = (
  paced: PacedRefetchMs,
): PacedRefetchMs | typeof settledPollMs =>
  paced === 0 ? settledPollMs : paced;

export const usePerformance = (): PerformanceReply | undefined =>
  useQuery({
    queryKey: performanceKey,
    queryFn: getPerformance,
    refetchInterval: (current) =>
      orSettled(
        pacedRefetchMs(
          current,
          pollMs[progressOf(current.state.data)],
          "pending",
        ),
      ),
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
