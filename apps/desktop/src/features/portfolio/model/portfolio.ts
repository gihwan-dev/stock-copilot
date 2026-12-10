import { useIsFetching, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  retryableRefetchMs,
  toScreenState,
  type AllocationView,
  type HoldingStopReading,
  type HoldingStopsView,
  type IpcFailure,
  type PortfolioView,
  type ScreenSources,
  type ScreenState,
} from "../../../shared/ipc";
import {
  queryKeys,
  screenKeys,
  type EntityId,
  type Result,
} from "../../../shared/lib";
import {
  detach,
  pacedRefetchMs,
  type PacedRefetchMs,
} from "../../../shared/platform";

export type RefetchPhase = "idle" | "fetching";

export type PortfolioScreenState = ScreenState<PortfolioView>;

export type AllocationScreenState = ScreenState<AllocationView>;

export const usePortfolio = (
  load: ScreenSources["portfolio"],
  availability: "enabled" | "waiting",
): {
  readonly view: PortfolioScreenState;
  readonly retry: () => void;
  readonly phase: RefetchPhase;
} => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.portfolio,
    queryFn: load,
    enabled: availability === "enabled",
    refetchInterval: (current): PacedRefetchMs =>
      pacedRefetchMs(
        current,
        retryableRefetchMs(current.state.data),
        "failure",
      ),
  });
  return {
    view: toScreenState(query.data, () => "filled"),
    phase: query.isFetching ? "fetching" : "idle",
    retry: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: [queryKeys.portfolio, queryKeys.allocation],
      });
    },
  };
};

const sectorPending = (
  reply: Result<AllocationView, IpcFailure> | undefined,
): "yes" | "no" =>
  reply?.kind === "ok" && reply.value.sectorRefresh === "pending"
    ? "yes"
    : "no";

export const useAllocation = (
  load: ScreenSources["allocation"],
): AllocationScreenState => {
  const query = useQuery({
    queryKey: screenKeys.allocation,
    queryFn: load,
    refetchInterval: (current): PacedRefetchMs =>
      sectorPending(current.state.data) === "yes"
        ? pacedRefetchMs(current, 2000, "pending")
        : pacedRefetchMs(
            current,
            retryableRefetchMs(current.state.data),
            "failure",
          ),
  });
  return toScreenState(query.data, (data) =>
    data.instruments.length === 0 ? "empty" : "filled",
  );
};

export type AllocationActivity = "idle" | "fetching" | "sector-pending";

export const useAllocationActivity = (
  load: ScreenSources["allocation"],
): AllocationActivity => {
  const observed = useQuery({
    queryKey: screenKeys.allocation,
    queryFn: load,
    enabled: false,
  });
  const fetching = useIsFetching({ queryKey: screenKeys.allocation }) > 0;
  if (
    observed.data?.kind === "ok" &&
    observed.data.value.sectorRefresh === "pending"
  )
    return "sector-pending";
  return fetching ? "fetching" : "idle";
};

export type HoldingStopsState = ScreenState<HoldingStopsView>;

type HoldingStopsPolling = "failure" | "pending" | "settled";

const holdingStopsPolling = (
  reply: Result<HoldingStopsView, IpcFailure> | undefined,
): HoldingStopsPolling => {
  if (reply === undefined) return "settled";
  if (reply.kind === "err") return "failure";
  return reply.value.rows.some((row) => row.reading.kind === "delayed")
    ? "pending"
    : "settled";
};

const holdingStopsRefetchMs = (
  current: Parameters<typeof pacedRefetchMs>[0],
  polling: HoldingStopsPolling,
): PacedRefetchMs =>
  polling === "settled"
    ? pacedRefetchMs(current, 0, "pending")
    : pacedRefetchMs(current, 15_000, polling);

export const useHoldingStops = (
  load: ScreenSources["holdingStops"],
): HoldingStopsState => {
  const query = useQuery({
    queryKey: screenKeys.holdingStops,
    queryFn: load,
    refetchInterval: (current): PacedRefetchMs =>
      holdingStopsRefetchMs(current, holdingStopsPolling(current.state.data)),
  });
  return toScreenState(query.data, () => "filled");
};

export const useHoldingStopsPhase = (): RefetchPhase =>
  useIsFetching({ queryKey: screenKeys.holdingStops }) > 0
    ? "fetching"
    : "idle";

export type StopCellState =
  | HoldingStopReading
  | { readonly kind: "loading" }
  | { readonly kind: "failed" };

export const stopOf = (
  stops: HoldingStopsState,
  holding: EntityId,
): StopCellState => {
  switch (stops.status) {
    case "loading":
      return { kind: "loading" };
    case "error":
      return { kind: "failed" };
    case "empty":
      return { kind: "unavailable" };
    case "ready":
      return (
        stops.data.rows.find((row) => row.id === holding)?.reading ?? {
          kind: "unavailable",
        }
      );
  }
};
