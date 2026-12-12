import { useState } from "react";
import {
  type QueryClient,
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
  type JournalRemovedView,
  type JournalView,
  type JournalWrittenView,
  type ScreenState,
} from "../../../shared/ipc";
import {
  emptyFreeText,
  err,
  parseInputValue,
  queryKeys,
  screenKeys,
  type EntityId,
  type FreeText,
  type Result,
} from "../../../shared/lib";
import { detach, focusFirstTarget } from "../../../shared/platform";
import { useJournalReviewActivity } from "./folder";

const journalWriteKey = ["journal", "write"] as const;
const journalRemoveKey = ["journal", "remove"] as const;

const invalidInput: Result<JournalWrittenView, IpcFailure> = err({
  kind: "command",
  error: { kind: "user-fixable" },
});

type JournalPhase = "idle" | "fetching";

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

const storeDraft = (queryClient: QueryClient, next: FreeText): void => {
  const query = queryClient
    .getQueryCache()
    .find<FreeText>({ queryKey: queryKeys.journalDraft });
  if (query !== undefined) query.setState({ data: next });
};

export const useJournalDraft = (): readonly [
  FreeText,
  (next: FreeText) => void,
] => {
  const queryClient = useQueryClient();
  const cached = useQuery({
    queryKey: queryKeys.journalDraft,
    queryFn: (): FreeText =>
      queryClient.getQueryData<FreeText>(queryKeys.journalDraft) ??
      emptyFreeText,
    initialData: emptyFreeText,
    staleTime: Infinity,
    gcTime: Infinity,
  }).data;
  const [shown, setShown] = useState(cached);
  if (shown !== cached) setShown(cached);
  return [
    cached,
    (next): void => {
      storeDraft(queryClient, next);
      setShown(next);
    },
  ];
};

const restoreDraft = (queryClient: QueryClient, text: FreeText): void => {
  const current = queryClient.getQueryData<FreeText>(queryKeys.journalDraft);
  if (current === undefined || current.trim() === "")
    storeDraft(queryClient, text);
};

export const useJournalWriter = (
  client: JournalClient,
): {
  readonly state: JournalWriteState;
  readonly write: (text: FreeText) => void;
} => {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    mutationKey: journalWriteKey,
    mutationFn: (text: FreeText) => {
      const input = parseInputValue(text);
      return input.kind === "err"
        ? Promise.resolve(invalidInput)
        : client.add(input.value);
    },
    onSuccess: (reply, text): void => {
      if (reply.kind === "err") {
        restoreDraft(queryClient, text);
        return;
      }
      detach({
        kind: "invalidate-queries",
        client: queryClient,
        keys: [queryKeys.journal],
      });
    },
  });
  return {
    state: mutation.isPending ? "pending" : settledState(mutation.data),
    write: (text): void => {
      mutation.mutate(text);
    },
  };
};

export type JournalRemoveState = "idle" | "pending" | "failed";

const removeState = (
  reply: Result<JournalRemovedView, IpcFailure> | undefined,
): JournalRemoveState =>
  reply === undefined || reply.kind === "ok" ? "idle" : "failed";

type Removal = {
  readonly entryId: EntityId;
  readonly focusAfter: readonly EntityId[];
};

export const useJournalRemover = (
  client: JournalClient,
): {
  readonly state: JournalRemoveState;
  readonly failedEntry: EntityId | undefined;
  readonly remove: (removal: Removal) => void;
  readonly clear: () => void;
} => {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    mutationKey: journalRemoveKey,
    mutationFn: (removal: Removal) => client.remove(removal.entryId),
    onSuccess: (reply, removal): void => {
      if (reply.kind === "err") return;
      detach({
        kind: "invalidate-queries",
        client: queryClient,
        keys: [queryKeys.journal],
        afterwards: (): void => {
          focusFirstTarget(removal.focusAfter);
        },
      });
    },
  });
  const state = mutation.isPending ? "pending" : removeState(mutation.data);
  return {
    state,
    failedEntry: state === "failed" ? mutation.variables?.entryId : undefined,
    remove: (removal): void => {
      mutation.mutate(removal);
    },
    clear: (): void => {
      mutation.reset();
    },
  };
};

type JournalActivity =
  "idle" | "reading" | "writing" | "removing" | "reviewing";

export const useJournalActivityPhase = (): JournalActivity => {
  const writing = useIsMutating({ mutationKey: journalWriteKey });
  const removing = useIsMutating({ mutationKey: journalRemoveKey });
  const reading = useIsFetching({ queryKey: screenKeys.journal });
  const reviewing = useJournalReviewActivity();
  if (writing > 0) return "writing";
  if (removing > 0) return "removing";
  if (reviewing === "running") return "reviewing";
  return reading > 0 ? "reading" : "idle";
};
