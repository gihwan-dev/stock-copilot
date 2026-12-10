import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  activityRefreshMs,
  openExternal,
  retryRefetchPhase,
  retryableRefetchMs,
  toScreenState,
  type ActivityRefreshMs,
  type BriefingSummary,
  type BriefingsView,
  type JobRunClient,
  type ScreenSources,
  type ScreenState,
} from "../../../shared/ipc";
import { queryKeys, screenKeys, type ExternalUrl } from "../../../shared/lib";
import {
  detach,
  pacedRefetchMs,
  type PacedRefetchMs,
} from "../../../shared/platform";
import {
  briefingActivity,
  type BriefingActivity,
  type ActivityScope,
} from "./activity";

export type LinkVerdict = "allow" | "deny";

export const linkVerdict = (
  briefing: BriefingSummary,
  url: ExternalUrl,
): LinkVerdict => {
  if (briefing.outcome.kind === "failed") return "deny";
  return briefing.outcome.sources.some((source) => source.url === url)
    ? "allow"
    : "deny";
};

export type SummaryBriefingSelection = {
  readonly display: BriefingSummary;
  readonly failedUpdate: BriefingSummary | undefined;
};

export const selectSummaryBriefing = (
  latest: BriefingSummary,
  past: readonly BriefingSummary[],
): SummaryBriefingSelection => {
  if (latest.outcome.kind !== "failed") {
    return { display: latest, failedUpdate: undefined };
  }
  const previous = past.find((briefing) => briefing.outcome.kind !== "failed");
  if (previous === undefined) {
    return { display: latest, failedUpdate: undefined };
  }
  return { display: previous, failedUpdate: latest };
};

type BriefingScope = "latest" | "past";

const fill = (
  view: BriefingsView,
  scope: BriefingScope,
): "filled" | "empty" => {
  if (scope === "latest") return view.latest === undefined ? "empty" : "filled";
  return view.past.length === 0 ? "empty" : "filled";
};

export type BriefingRefetchPhase = "idle" | "fetching";

export const useBriefings = (
  load: ScreenSources["briefings"],
  scope: BriefingScope,
): {
  readonly view: ScreenState<BriefingsView>;
  readonly retry: () => void;
  readonly phase: BriefingRefetchPhase;
} => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.briefings,
    queryFn: load,
    refetchInterval: (current): PacedRefetchMs =>
      pacedRefetchMs(
        current,
        retryableRefetchMs(current.state.data),
        "failure",
      ),
  });
  return {
    view: toScreenState(query.data, (data) => fill(data, scope)),
    phase: retryRefetchPhase(query.fetchStatus, query.data),
    retry: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: [queryKeys.briefings],
      });
    },
  };
};

export const useBriefingActivity = (
  load: JobRunClient["load"],
  mode: "load" | "observe" = "load",
): ((scope: ActivityScope) => BriefingActivity) => {
  const query = useQuery({
    queryKey: [...queryKeys.status, "activity"],
    queryFn: load,
    enabled: mode === "load",
    refetchInterval: (current): ActivityRefreshMs =>
      activityRefreshMs(current.state.data),
  });
  const view = query.data?.kind === "ok" ? query.data.value : undefined;
  return (scope): BriefingActivity => briefingActivity(view, scope);
};

export const useOpenSource = (): ((url: ExternalUrl) => void) => {
  const mutation = useMutation({ mutationFn: openExternal });
  return (url): void => {
    mutation.mutate(url);
  };
};
