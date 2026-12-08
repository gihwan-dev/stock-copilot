import { useIsFetching, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  getLiveTelemetry,
  type IpcFailure,
  type LiveTelemetryView,
} from "../../../shared/ipc";
import {
  queryKeys,
  type AppQueryKey,
  type Result,
  type Timestamp,
} from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export type FetchPhase = "idle" | "fetching";

export type LiveTelemetryLoad = () => Promise<
  Result<LiveTelemetryView, IpcFailure>
>;

export type LiveTelemetryState = {
  readonly view: LiveTelemetryView | undefined;
  readonly serverNow: Timestamp | undefined;
  readonly fetchPhase: FetchPhase;
  readonly loading: "loading" | "settled";
  readonly refreshNow: () => void;
};

const refreshKeys: readonly AppQueryKey[] = [
  queryKeys.portfolio,
  queryKeys.allocation,
  queryKeys.instruments,
  queryKeys.signals,
  queryKeys.briefings,
  queryKeys.importantDisclosures,
  queryKeys.weeklyReview,
  queryKeys.dashboardResearch,
  queryKeys.orders,
  queryKeys.transactions,
  queryKeys.status,
  queryKeys.liveTelemetry,
];

const telemetryPollMs = 15_000;

export const useLiveTelemetry = (
  load: LiveTelemetryLoad = getLiveTelemetry,
): LiveTelemetryState => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: queryKeys.liveTelemetry,
    queryFn: load,
    refetchInterval: telemetryPollMs,
  });
  const fetchPhase: FetchPhase =
    useIsFetching({
      predicate: (entry) => entry.queryKey.at(0) !== "live-telemetry",
    }) > 0
      ? "fetching"
      : "idle";
  const view = query.data?.kind === "ok" ? query.data.value : undefined;
  return {
    view,
    serverNow: view?.serverNow,
    fetchPhase,
    loading: query.isPending ? "loading" : "settled",
    refreshNow: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: refreshKeys,
      });
    },
  };
};
