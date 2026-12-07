import {
  QueryClient,
  queryOptions,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useEffect } from "react";
import type { EntityId } from "../lib";
import { subscribeApprovalRequests } from "./detach";

const showSignalsEvent = "stock-copilot:show-signals";
const spotlightMillis = 4000;
const revealMargin = 16;

type DockPending = "idle" | "pending";

type Spotlight =
  | { readonly kind: "none" }
  | { readonly kind: "lit"; readonly proposal: EntityId }
  | { readonly kind: "remembered"; readonly proposal: EntityId };

type SignalCardProposal = {
  readonly proposal?: EntityId | undefined;
};

const unlit: Spotlight = { kind: "none" };
const lit = (proposal: EntityId): Spotlight => ({ kind: "lit", proposal });
const remembered = (proposal: EntityId): Spotlight => ({
  kind: "remembered",
  proposal,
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

const guideStore = new QueryClient({
  defaultOptions: { queries: { gcTime: Infinity } },
});
const fallbackDockKey = ["signal-dock-fallback"] as const;
const handledEventKey = ["signal-dock-handled"] as const;
const recordedEventKey = ["signal-dock-recorded"] as const;

const clearDockPending = (client: Readonly<QueryClient>): void => {
  guideStore.setQueryData<DockPending>(fallbackDockKey, "idle");
  client.setQueryData<DockPending>(dockRequestOptions.queryKey, "idle");
};

const relight = (current: Spotlight | undefined): Spotlight =>
  current !== undefined && current.kind !== "none"
    ? lit(current.proposal)
    : unlit;

const hasTarget = (
  cards: readonly SignalCardProposal[] | undefined,
  proposal: EntityId,
): "present" | "absent" =>
  cards === undefined || cards.some((card) => card.proposal === proposal)
    ? "present"
    : "absent";

export const showSignalCards = (): void => {
  const request = new Event(showSignalsEvent);
  document.dispatchEvent(request);
  if (
    guideStore.getQueryData<Readonly<Event>>(handledEventKey) !== request &&
    guideStore.getQueryData<Readonly<Event>>(recordedEventKey) !== request
  ) {
    guideStore.setQueryData<DockPending>(fallbackDockKey, "pending");
  }
};

export const useSignalCardRequests = (onShow: () => void): void => {
  useEffect(() => {
    document.addEventListener(showSignalsEvent, onShow);
    return (): void => {
      document.removeEventListener(showSignalsEvent, onShow);
    };
  }, [onShow]);
};

export const useSignalDockRequests = (
  show: ((panel: "signals") => void) | undefined,
): void => {
  const client = useQueryClient();
  const { data: appPending } = useQuery(dockRequestOptions);
  useEffect(() => {
    if (show === undefined) return undefined;
    const consume = (): void => {
      clearDockPending(client);
      show("signals");
    };
    const onShow = (event: Readonly<Event>): void => {
      guideStore.setQueryData<Readonly<Event>>(handledEventKey, event);
      consume();
    };
    if (
      appPending === "pending" ||
      guideStore.getQueryData<DockPending>(fallbackDockKey) === "pending"
    ) {
      consume();
    }
    document.addEventListener(showSignalsEvent, onShow);
    return (): void => {
      document.removeEventListener(showSignalsEvent, onShow);
    };
  }, [appPending, client, show]);
};

const scrollerOf = (target: Readonly<Element>): Element | undefined =>
  Array.from(document.querySelectorAll("[data-scroll-viewport]")).findLast(
    (node) => node.contains(target) && node.scrollHeight > node.clientHeight,
  );

const revealSpotlight = (): void => {
  const card = document.querySelector("[data-spotlight]");
  const scroller = card === null ? undefined : scrollerOf(card);
  if (card === null || scroller === undefined) return;
  const view = scroller.getBoundingClientRect();
  const top = card.getBoundingClientRect().top - view.top - revealMargin;
  const action = card.querySelector("button:not([aria-expanded])");
  const overflow =
    action === null
      ? Math.min(0, top)
      : action.getBoundingClientRect().bottom - view.bottom + revealMargin;
  scroller.scrollBy({
    top: overflow > top ? overflow : Math.min(Math.max(0, overflow), top),
  });
};

export const useApprovalRequestMemory = (): void => {
  const client = useQueryClient();
  useEffect(() => {
    const unsubscribe = subscribeApprovalRequests((proposal): void => {
      client.setQueryData<Spotlight>(spotlightOptions.queryKey, lit(proposal));
    });
    const onShow = (event: Readonly<Event>): void => {
      client.setQueryData<Spotlight>(spotlightOptions.queryKey, relight);
      if (guideStore.getQueryData<Readonly<Event>>(handledEventKey) !== event) {
        guideStore.setQueryData<Readonly<Event>>(recordedEventKey, event);
        client.setQueryData<DockPending>(
          dockRequestOptions.queryKey,
          "pending",
        );
      }
    };
    document.addEventListener(showSignalsEvent, onShow);
    return (): void => {
      unsubscribe();
      document.removeEventListener(showSignalsEvent, onShow);
    };
  }, [client]);
};

export const useSignalSpotlight = (
  cards?: readonly SignalCardProposal[],
): EntityId | undefined => {
  const client = useQueryClient();
  const { data } = useQuery(spotlightOptions);
  const proposal = data?.kind === "lit" ? data.proposal : undefined;
  const present =
    proposal === undefined ? "absent" : hasTarget(cards, proposal);
  useEffect(() => {
    if (proposal === undefined || present === "absent") return undefined;
    const frame = requestAnimationFrame(revealSpotlight);
    return (): void => {
      cancelAnimationFrame(frame);
    };
  }, [cards, data, present, proposal]);
  useEffect(() => {
    if (data?.kind !== "lit" || present === "absent") return undefined;
    const timer = setTimeout((): void => {
      client.setQueryData<Spotlight>(spotlightOptions.queryKey, (current) =>
        current === data ? remembered(data.proposal) : (current ?? unlit),
      );
    }, spotlightMillis);
    return (): void => {
      clearTimeout(timer);
    };
  }, [client, data, present]);
  return proposal;
};
