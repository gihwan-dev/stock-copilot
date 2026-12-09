import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  openExternal,
  retryRefetchPhase,
  toScreenState,
  type ImportantDisclosureLine,
  type ScreenSources,
  type ScreenState,
} from "../../../shared/ipc";
import {
  queryKeys,
  screenKeys,
  type ExternalUrl,
  type Timestamp,
} from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export type DisclosuresRefetchPhase = "idle" | "fetching";

export const useImportantDisclosures = (
  load: ScreenSources["importantDisclosures"],
): {
  readonly view: ScreenState<{
    readonly cards: readonly ImportantDisclosureLine[];
    readonly checkedAt?: Timestamp | undefined;
  }>;
  readonly checkedAt: Timestamp | undefined;
  readonly phase: DisclosuresRefetchPhase;
  readonly retry: () => void;
} => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.importantDisclosures,
    queryFn: load,
  });
  return {
    view: toScreenState(query.data, (data) =>
      data.cards.length === 0 ? "empty" : "filled",
    ),
    checkedAt:
      query.data?.kind === "ok" ? query.data.value.checkedAt : undefined,
    phase: retryRefetchPhase(query.fetchStatus, query.data),
    retry: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: [queryKeys.importantDisclosures],
      });
    },
  };
};

export const useOpenDisclosure = (): ((url: ExternalUrl) => void) => {
  const mutation = useMutation({ mutationFn: openExternal });
  return (url): void => {
    mutation.mutate(url);
  };
};
