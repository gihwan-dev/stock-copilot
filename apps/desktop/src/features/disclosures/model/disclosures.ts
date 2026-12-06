import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  openExternal,
  toScreenState,
  type ImportantDisclosuresView,
  type ScreenSources,
  type ScreenState,
} from "../../../shared/ipc";
import { queryKeys, screenKeys, type ExternalUrl } from "../../../shared/lib";
import { detach } from "../../../shared/platform";

const refreshMs = 60_000;

export const useImportantDisclosures = (
  load: ScreenSources["importantDisclosures"],
): {
  readonly view: ScreenState<ImportantDisclosuresView>;
  readonly retry: () => void;
} => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.importantDisclosures,
    queryFn: load,
    refetchInterval: refreshMs,
  });
  return {
    view: toScreenState(query.data, (data) =>
      data.cards.length === 0 ? "empty" : "filled",
    ),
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
