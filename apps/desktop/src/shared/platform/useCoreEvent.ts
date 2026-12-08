import {
  QueryClient,
  queryOptions,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useEffect, useEffectEvent, useState } from "react";
import {
  coreInvalidationPlans,
  type CandleCanvasScene,
  type EntityId,
  type FreeText,
} from "../lib";
import {
  detach,
  subscribeApprovalRequests,
  subscribeCoreEvents,
} from "./detach";

type DockPending = "idle" | "pending";
type Spotlight =
  | { readonly kind: "none" }
  | { readonly kind: "lit" | "remembered"; readonly proposal: EntityId };

const unlit: Spotlight = { kind: "none" };
const fallbackDockKey = ["signal-dock-fallback"] as const;
const handledKey = ["signal-dock-handled"] as const;
const recordedKey = ["signal-dock-recorded"] as const;
const dockStore = new QueryClient({
  defaultOptions: { queries: { gcTime: Infinity } },
});

const dockRequestOptions = queryOptions({
  queryKey: ["signal-dock-request"],
  queryFn: (): Promise<DockPending> => Promise.resolve("idle"),
  enabled: false,
  staleTime: Infinity,
  gcTime: Infinity,
});

const spotlightOptions = queryOptions({
  queryKey: ["signal-spotlight"],
  queryFn: (): Promise<Spotlight> => Promise.resolve(unlit),
  enabled: false,
  staleTime: Infinity,
  gcTime: Infinity,
  structuralSharing: false,
});

export const markFallbackIfUnhandled = (token: EntityId): void => {
  if (
    dockStore.getQueryData<EntityId>(handledKey) !== token &&
    dockStore.getQueryData<EntityId>(recordedKey) !== token
  )
    dockStore.setQueryData<DockPending>(fallbackDockKey, "pending");
};

export const useSignalDockState = (
  show: ((panel: "signals") => void) | undefined,
  subscribe: (onToken: (token: EntityId) => void) => () => void,
): void => {
  const client = useQueryClient();
  const { data: appPending } = useQuery(dockRequestOptions);
  useEffect(() => {
    if (show === undefined) return undefined;
    const consume = (): void => {
      dockStore.setQueryData<DockPending>(fallbackDockKey, "idle");
      client.setQueryData<DockPending>(dockRequestOptions.queryKey, "idle");
      show("signals");
    };
    if (
      appPending === "pending" ||
      dockStore.getQueryData<DockPending>(fallbackDockKey) === "pending"
    )
      consume();
    return subscribe((token): void => {
      dockStore.setQueryData<EntityId>(handledKey, token);
      consume();
    });
  }, [appPending, client, show, subscribe]);
};

export const useApprovalMemoryState = (
  subscribe: (onToken: (token: EntityId) => void) => () => void,
): void => {
  const client = useQueryClient();
  useEffect(() => {
    const unsub = subscribeApprovalRequests((proposal): void => {
      const next: Spotlight = { kind: "lit", proposal };
      client.setQueryData(spotlightOptions.queryKey, next);
    });
    const unsubShow = subscribe((token): void => {
      client.setQueryData<Spotlight>(spotlightOptions.queryKey, (cur) =>
        cur !== undefined && cur.kind !== "none"
          ? { kind: "lit", proposal: cur.proposal }
          : unlit,
      );
      if (dockStore.getQueryData<EntityId>(handledKey) !== token) {
        dockStore.setQueryData<EntityId>(recordedKey, token);
        client.setQueryData<DockPending>(
          dockRequestOptions.queryKey,
          "pending",
        );
      }
    });
    return (): void => {
      unsub();
      unsubShow();
    };
  }, [client, subscribe]);
};

export const useSpotlightState = (
  cards: readonly { readonly proposal?: EntityId | undefined }[] | undefined,
  hooks: {
    readonly reveal: () => () => void;
    readonly afterFade: (onDone: () => void) => () => void;
  },
): EntityId | undefined => {
  const client = useQueryClient();
  const { data } = useQuery(spotlightOptions);
  const proposal = data?.kind === "lit" ? data.proposal : undefined;
  const present =
    proposal === undefined ||
    (cards !== undefined && !cards.some((c) => c.proposal === proposal))
      ? "absent"
      : "present";
  useEffect(
    () => (present === "present" ? hooks.reveal() : undefined),
    [cards, data, present, hooks],
  );
  useEffect(() => {
    if (data?.kind !== "lit" || present === "absent") return undefined;
    return hooks.afterFade((): void => {
      client.setQueryData<Spotlight>(spotlightOptions.queryKey, (cur) =>
        cur === data
          ? { kind: "remembered", proposal: data.proposal }
          : (cur ?? unlit),
      );
    });
  }, [client, data, present, hooks]);
  return proposal;
};

export const useFollowEffect = (
  key: FreeText,
  attach: (
    mode: "pinned" | "free",
    setMode: (next: "pinned" | "free") => void,
  ) => (() => void) | undefined,
): void => {
  const [follow, setFollow] = useState<"pinned" | "free">("pinned");
  const start = useEffectEvent(attach);
  useEffect(() => start(follow, setFollow), [key, follow]);
};

export const useFlagEffect = (
  enabled: "yes" | "no",
  key: FreeText,
  attach: () => (() => void) | undefined,
): void => {
  const start = useEffectEvent(attach);
  useEffect(() => (enabled === "yes" ? start() : undefined), [enabled, key]);
};

export const usePickerHost = (
  mode: "idle" | "picking" | undefined,
  attachGlobal: () => (() => void) | undefined,
  attachActive: () => (() => void) | undefined,
): void => {
  const startGlobal = useEffectEvent(attachGlobal);
  const startActive = useEffectEvent(attachActive);
  useEffect(() => (mode === undefined ? undefined : startGlobal()), [mode]);
  useEffect(() => (mode === "picking" ? startActive() : undefined), [mode]);
};

export const useCanvasEffect = (
  scene: CandleCanvasScene,
  onDraw: () => void,
  onWatch: (draw: () => void) => (() => void) | undefined,
): void => {
  const draw = useEffectEvent(onDraw);
  const watch = useEffectEvent(() => onWatch(draw));
  useEffect(() => {
    draw();
  }, [scene]);
  useEffect(() => {
    const cleanup = watch();
    return cleanup;
  }, []);
};

export const useMountEffect = (
  attach: () => (() => void) | undefined,
): void => {
  const start = useEffectEvent(attach);
  useEffect(() => {
    const cleanup = start();
    return cleanup;
  }, []);
};

export const useCoreEvent = (): void => {
  const client = useQueryClient();
  useEffect(
    () =>
      subscribeCoreEvents((event): void => {
        const plan = coreInvalidationPlans[event.category];
        if (event.kind === "StoredDataChanged")
          detach({ kind: "reset-chat", client });
        if (plan.scope === "all") detach({ kind: "invalidate-all", client });
        else if (plan.keys.length > 0)
          detach({ kind: "invalidate-queries", client, keys: plan.keys });
      }),
    [client],
  );
};

export const useNavigationEvent = (openDataStatus: () => void): void => {
  useEffect(
    () =>
      subscribeCoreEvents((event): void => {
        if (event.category === "navigation") openDataStatus();
      }),
    [openDataStatus],
  );
};
