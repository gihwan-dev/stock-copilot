import type { QueryState } from "@tanstack/react-query";
import type {
  AllocationView,
  HoldingStopReading,
  IpcFailure,
  PerformanceLine,
} from "../../../shared/ipc";
import type { Result } from "../../../shared/lib";
import { pacedRefetchMs, retryPacedRefetchMs } from "../../../shared/platform";

type PacedRefetchMs = ReturnType<typeof pacedRefetchMs>;

type Paced<T> = { readonly state: QueryState<Result<T, IpcFailure>> };

export const allocationRefetchMs = (
  query: Paced<Pick<AllocationView, "sectorRefresh">>,
): PacedRefetchMs => {
  const reply = query.state.data;
  return reply?.kind === "ok" && reply.value.sectorRefresh === "pending"
    ? pacedRefetchMs(query, 2000)
    : retryPacedRefetchMs(query);
};

type StopRows = {
  readonly rows: readonly {
    readonly reading: Pick<HoldingStopReading, "kind">;
  }[];
};

const holdingStopsBase = (
  reply: Result<StopRows, IpcFailure> | undefined,
): 15_000 | 0 => {
  if (reply === undefined) return 0;
  if (reply.kind === "err") return 15_000;
  return reply.value.rows.some((row) => row.reading.kind === "delayed")
    ? 15_000
    : 0;
};

export const holdingStopsRefetchMs = (query: Paced<StopRows>): PacedRefetchMs =>
  pacedRefetchMs(query, holdingStopsBase(query.state.data));

type PerformanceLines = {
  readonly lines: readonly Pick<PerformanceLine, "status">[];
};

type PerformanceProgress = "calculating" | "waiting" | "settled";

export const progressOf = (
  reply: Result<PerformanceLines, IpcFailure> | undefined,
): PerformanceProgress => {
  if (reply?.kind !== "ok") return "settled";
  if (reply.value.lines.some((line) => line.status === "calculating"))
    return "calculating";
  if (reply.value.lines.some((line) => line.status === "waiting"))
    return "waiting";
  return "settled";
};

const progressPollMs = {
  calculating: 2000,
  waiting: 10_000,
  settled: 0,
} as const;

const settledPollMs = 600_000;

export const performanceRefetchMs = (
  query: Paced<PerformanceLines>,
): PacedRefetchMs | typeof settledPollMs => {
  const paced = pacedRefetchMs(
    query,
    progressPollMs[progressOf(query.state.data)],
  );
  return paced === 0 ? settledPollMs : paced;
};
