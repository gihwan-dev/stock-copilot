import { useQuery } from "@tanstack/react-query";
import type { DataStatusView, IpcFailure } from "../../../shared/ipc";
import { queryKeys, type Result } from "../../../shared/lib";

const refreshMs = 30_000;

export type DataStatusRefetchPhase = "idle" | "fetching";

export type DataStatusState =
  | { readonly status: "loading" }
  | { readonly status: "error" }
  | { readonly status: "ready"; readonly data: DataStatusView };

export const useDataStatus = (
  load: () => Promise<Result<DataStatusView, IpcFailure>>,
): {
  readonly state: DataStatusState;
  readonly phase: DataStatusRefetchPhase;
} => {
  const query = useQuery({
    queryKey: [...queryKeys.status, "data"],
    queryFn: load,
    refetchInterval: refreshMs,
  });
  const phase: DataStatusRefetchPhase =
    query.isFetching && query.data !== undefined ? "fetching" : "idle";
  const reply = query.data;
  if (reply === undefined) return { state: { status: "loading" }, phase };
  if (reply.kind === "err") return { state: { status: "error" }, phase };
  return { state: { status: "ready", data: reply.value }, phase };
};
