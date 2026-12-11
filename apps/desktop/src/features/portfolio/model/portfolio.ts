import { useIsFetching, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  retryableRefetchMs,
  toScreenState,
  type AllocationView,
  type HoldingStopReading,
  type HoldingStopsView,
  type PortfolioView,
  type RetryableRefetchMs,
  type ScreenSources,
  type ScreenState,
} from "../../../shared/ipc";
import { queryKeys, screenKeys, type EntityId } from "../../../shared/lib";
import { detach } from "../../../shared/platform";
import { allocationRefetchMs, holdingStopsRefetchMs } from "./refetch";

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
    phase: query.isFetching ? "fetching" : "idle",
    retry: (): void => {
      detach({
        kind: "retry-queries",
        client,
        keys: [queryKeys.portfolio, queryKeys.allocation],
      });
    },
  };
};

export const useAllocation = (
  load: ScreenSources["allocation"],
): AllocationScreenState => {
  const query = useQuery({
    queryKey: screenKeys.allocation,
    queryFn: load,
    refetchInterval: allocationRefetchMs,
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

export const useHoldingStops = (
  load: ScreenSources["holdingStops"],
): HoldingStopsState => {
  const query = useQuery({
    queryKey: screenKeys.holdingStops,
    queryFn: load,
    refetchInterval: holdingStopsRefetchMs,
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
