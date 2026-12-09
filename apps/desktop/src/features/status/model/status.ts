import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  retryRefetchPhase,
  toScreenState,
  type ScreenSources,
  type ScreenState,
  type StatusView,
} from "../../../shared/ipc";
import { queryKeys, screenKeys } from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export type StatusScreenState = ScreenState<StatusView>;
export type StatusRefetchPhase = "idle" | "fetching";

export const useStatus = (
  load: ScreenSources["status"],
): {
  readonly view: StatusScreenState;
  readonly phase: StatusRefetchPhase;
  readonly retry: () => void;
} => {
  const client = useQueryClient();
  const query = useQuery({ queryKey: screenKeys.status, queryFn: load });
  return {
    view: toScreenState(query.data, () => "filled"),
    phase: retryRefetchPhase(query.fetchStatus, query.data),
    retry: (): void => {
      detach({ kind: "invalidate-queries", client, keys: [queryKeys.status] });
    },
  };
};
