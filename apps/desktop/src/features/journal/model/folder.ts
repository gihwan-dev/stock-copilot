import { useMutation, useQuery } from "@tanstack/react-query";
import {
  getLiveTelemetry,
  journalReviewActivity,
  type IpcFailure,
  type JournalClient,
  type JournalFolderView,
  type LiveTelemetryView,
} from "../../../shared/ipc";
import { queryKeys, type Result } from "../../../shared/lib";

const journalOpenFolderKey = ["journal-folder", "open"] as const;

export const useJournalReviewActivity = (): ReturnType<
  typeof journalReviewActivity
> => {
  const telemetry = useQuery<Result<LiveTelemetryView, IpcFailure>>({
    queryKey: queryKeys.liveTelemetry,
    queryFn: getLiveTelemetry,
    enabled: false,
  });
  return journalReviewActivity(telemetry.data);
};

export type JournalFolderState =
  | { readonly status: "loading" }
  | { readonly status: "missing" }
  | { readonly status: "ready"; readonly folder: JournalFolderView };

export const useJournalFolder = (client: JournalClient): JournalFolderState => {
  const query = useQuery({
    queryKey: queryKeys.journalFolder,
    queryFn: client.folder,
    staleTime: Infinity,
  });
  if (query.data === undefined) return { status: "loading" };
  return query.data.kind === "ok"
    ? { status: "ready", folder: query.data.value }
    : { status: "missing" };
};

type JournalOpenState = "idle" | "pending" | "failed";

const openState = (
  reply: Result<{ readonly status: "opened" }, IpcFailure> | undefined,
): JournalOpenState =>
  reply === undefined || reply.kind === "ok" ? "idle" : "failed";

export const useJournalFolderOpener = (
  client: JournalClient,
): {
  readonly state: JournalOpenState;
  readonly open: () => void;
} => {
  const mutation = useMutation({
    mutationKey: journalOpenFolderKey,
    mutationFn: () => client.openFolder(),
  });
  return {
    state: mutation.isPending ? "pending" : openState(mutation.data),
    open: (): void => {
      mutation.mutate();
    },
  };
};
