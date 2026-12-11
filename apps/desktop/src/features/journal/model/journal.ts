import {
  useIsFetching,
  useIsMutating,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import {
  toScreenState,
  type IpcFailure,
  type JournalClient,
  type JournalView,
  type JournalWrittenView,
  type ScreenState,
} from "../../../shared/ipc";
import {
  parseInputValue,
  queryKeys,
  screenKeys,
  type FreeText,
  type Result,
} from "../../../shared/lib";
import { detach } from "../../../shared/platform";

const journalWriteKey = ["journal", "write"] as const;

export type JournalPhase = "idle" | "fetching";

export const useJournal = (
  client: JournalClient,
): {
  readonly view: ScreenState<JournalView>;
  readonly asOf: JournalView["asOf"];
  readonly phase: JournalPhase;
  readonly retry: () => void;
} => {
  const queryClient = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.journal,
    queryFn: client.load,
  });
  return {
    view: toScreenState(query.data, (data) =>
      data.days.length === 0 ? "empty" : "filled",
    ),
    asOf: query.data?.kind === "ok" ? query.data.value.asOf : undefined,
    phase: query.fetchStatus === "fetching" ? "fetching" : "idle",
    retry: (): void => {
      detach({
        kind: "retry-queries",
        client: queryClient,
        keys: [queryKeys.journal],
      });
    },
  };
};

export type JournalWriteState = "idle" | "pending" | "too-long" | "failed";

const settledState = (
  reply: Result<JournalWrittenView, IpcFailure> | undefined,
): JournalWriteState => {
  if (reply === undefined || reply.kind === "ok") return "idle";
  return reply.error.kind === "command" &&
    reply.error.error.kind === "user-fixable"
    ? "too-long"
    : "failed";
};

export const useJournalWriter = (
  client: JournalClient,
  restore: (text: FreeText) => void,
): {
  readonly state: JournalWriteState;
  readonly write: (text: FreeText) => void;
} => {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    mutationKey: journalWriteKey,
    mutationFn: client.add,
  });
  return {
    state: mutation.isPending ? "pending" : settledState(mutation.data),
    write: (text): void => {
      const input = parseInputValue(text);
      if (input.kind === "err") return;
      mutation.mutate(input.value, {
        onSuccess: (reply): void => {
          if (reply.kind === "err") {
            restore(text);
            return;
          }
          detach({
            kind: "invalidate-queries",
            client: queryClient,
            keys: [queryKeys.journal],
          });
        },
      });
    },
  };
};

export type JournalActivity = "idle" | "reading" | "writing";

export const useJournalActivityPhase = (): JournalActivity => {
  const writing = useIsMutating({ mutationKey: journalWriteKey });
  const reading = useIsFetching({ queryKey: screenKeys.journal });
  if (writing > 0) return "writing";
  return reading > 0 ? "reading" : "idle";
};
