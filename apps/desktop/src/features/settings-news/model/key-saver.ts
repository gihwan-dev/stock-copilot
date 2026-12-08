import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type {
  NewsSettings,
  OptionalKey,
  SecretText,
  SettingsClient,
} from "../../../shared/ipc";
import { newsKey, stateOf, type NewsReply, type SaveState } from "./news";

export type KeyAction = "save" | "check";

export type KeySaver = {
  readonly state: SaveState;
  readonly action: KeyAction;
  readonly save: (secret: SecretText) => void;
  readonly check: () => void;
};

type KeyChecks = NewsSettings["checks"];

const pickCheck = (
  base: KeyChecks,
  from: KeyChecks,
  key: OptionalKey,
): KeyChecks => {
  if (from === undefined) return base;
  const kept = base ?? { dart: null, fred: null, ecos: null };
  switch (key) {
    case "dart":
      return { dart: from.dart, fred: kept.fred, ecos: kept.ecos };
    case "fred":
      return { dart: kept.dart, fred: from.fred, ecos: kept.ecos };
    case "ecos":
      return { dart: kept.dart, fred: kept.fred, ecos: from.ecos };
  }
};

const savedReply = (
  current: NewsReply | undefined,
  reply: NewsSettings,
  key: OptionalKey,
): NewsReply => ({
  kind: "ok",
  value: {
    ...reply,
    checks: pickCheck(
      current?.kind === "ok" ? current.value.checks : undefined,
      reply.checks,
      key,
    ),
  },
});

const checkedReply = (
  current: NewsReply | undefined,
  reply: NewsSettings,
  key: OptionalKey,
): NewsReply =>
  current?.kind === "ok"
    ? {
        kind: "ok",
        value: {
          ...current.value,
          checks: pickCheck(current.value.checks, reply.checks, key),
        },
      }
    : { kind: "ok", value: reply };

const saveQueue = { id: "news-key-save" } as const;
const checkQueues = {
  dart: { id: "news-key-check-dart" },
  fred: { id: "news-key-check-fred" },
  ecos: { id: "news-key-check-ecos" },
} as const;

type KeyRequest<T> = {
  readonly busy: "pending" | "settled";
  readonly send: (
    input: T,
    done: (reply: NewsReply | undefined) => void,
  ) => void;
};

const useSaveRequest = (
  client: SettingsClient,
  key: OptionalKey,
): KeyRequest<SecretText> => {
  const queryClient = useQueryClient();
  const saving = useMutation({
    scope: saveQueue,
    gcTime: 0,
    mutationFn: (secret: SecretText) => client.setOptionalKey(key, secret),
    onSuccess: (reply): NewsReply | undefined =>
      reply.kind === "ok"
        ? queryClient.setQueryData<NewsReply>(newsKey, (current) =>
            savedReply(current, reply.value, key),
          )
        : undefined,
  });
  return {
    busy: saving.isPending ? "pending" : "settled",
    send: (secret, done): void => {
      saving.mutate(secret, {
        onSettled: (reply): void => {
          saving.reset();
          done(reply);
        },
      });
    },
  };
};

const useCheckRequest = (
  client: SettingsClient,
  key: OptionalKey,
): KeyRequest<OptionalKey> => {
  const queryClient = useQueryClient();
  const checking = useMutation({
    scope: checkQueues[key],
    gcTime: 0,
    mutationFn: (target: OptionalKey) => client.checkOptionalKey(target),
    onSuccess: (reply): NewsReply | undefined =>
      reply.kind === "ok"
        ? queryClient.setQueryData<NewsReply>(newsKey, (current) =>
            checkedReply(current, reply.value, key),
          )
        : undefined,
  });
  return {
    busy: checking.isPending ? "pending" : "settled",
    send: (target, done): void => {
      checking.mutate(target, {
        onSettled: (reply): void => {
          checking.reset();
          done(reply);
        },
      });
    },
  };
};

export const useKeySaver = (
  client: SettingsClient,
  key: OptionalKey,
): KeySaver => {
  const saving = useSaveRequest(client, key);
  const checking = useCheckRequest(client, key);
  const [outcome, setOutcome] = useState<"none" | "ok" | "err">("none");
  const [action, setAction] = useState<KeyAction>("save");
  const check = (): void => {
    setOutcome("none");
    setAction("check");
    checking.send(key, (reply): void => {
      setOutcome(reply?.kind === "ok" ? "ok" : "err");
    });
  };
  const save = (secret: SecretText): void => {
    setOutcome("none");
    setAction("save");
    saving.send(secret, (reply): void => {
      if (reply?.kind === "ok") {
        check();
        return;
      }
      setOutcome("err");
    });
  };
  return {
    state: stateOf(
      saving.busy === "pending" || checking.busy === "pending"
        ? "pending"
        : "settled",
      outcome,
    ),
    action,
    save,
    check,
  };
};
