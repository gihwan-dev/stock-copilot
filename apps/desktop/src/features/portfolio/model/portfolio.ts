import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  retryableRefetchMs,
  toScreenState,
  type AllocationView,
  type HoldingStopReading,
  type HoldingStopsView,
  type IpcFailure,
  type PortfolioView,
  type RetryableRefetchMs,
  type ScreenSources,
  type ScreenState,
} from "../../../shared/ipc";
import {
  queryKeys,
  screenKeys,
  type EntityId,
  type Result,
} from "../../../shared/lib";
import { detach } from "../../../shared/platform";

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
    refetchInterval: (current): RetryableRefetchMs =>
      retryableRefetchMs(current.state.data),
  });
  return {
    view: toScreenState(query.data, () => "filled"),
    phase: query.isFetching && query.data !== undefined ? "fetching" : "idle",
    retry: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: [queryKeys.portfolio, queryKeys.allocation],
      });
    },
  };
};

export const useAllocation = (
  load: ScreenSources["allocation"],
): { readonly view: AllocationScreenState; readonly phase: RefetchPhase } => {
  const query = useQuery({
    queryKey: screenKeys.allocation,
    queryFn: load,
    refetchInterval: (state): RetryableRefetchMs => {
      const reply = state.state.data;
      if (reply?.kind === "ok" && reply.value.sectorRefresh === "pending") {
        return 2000;
      }
      return retryableRefetchMs(reply);
    },
  });
  return {
    view: toScreenState(query.data, (data) =>
      data.instruments.length === 0 ? "empty" : "filled",
    ),
    phase: query.isFetching && query.data !== undefined ? "fetching" : "idle",
  };
};

export type HoldingStopsState = ScreenState<HoldingStopsView>;

type HoldingStopsPolling = "retry" | "settled";

const holdingStopsPolling = (
  reply: Result<HoldingStopsView, IpcFailure> | undefined,
): HoldingStopsPolling => {
  if (reply === undefined) return "settled";
  if (reply.kind === "err") return "retry";
  return reply.value.rows.some((row) => row.reading.kind === "delayed")
    ? "retry"
    : "settled";
};

export const useHoldingStopsWithPhase = (
  load: ScreenSources["holdingStops"],
): { readonly state: HoldingStopsState; readonly phase: RefetchPhase } => {
  const query = useQuery({
    queryKey: screenKeys.holdingStops,
    queryFn: load,
    refetchInterval: (state) =>
      holdingStopsPolling(state.state.data) === "retry" ? 15_000 : false,
  });
  return {
    state: toScreenState(query.data, () => "filled"),
    phase: query.isFetching && query.data !== undefined ? "fetching" : "idle",
  };
};

export const useHoldingStops = (
  load: ScreenSources["holdingStops"],
): HoldingStopsState => useHoldingStopsWithPhase(load).state;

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
