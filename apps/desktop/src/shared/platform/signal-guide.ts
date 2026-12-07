import { queryOptions, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect } from "react";
import type { EntityId } from "../lib";
import { subscribeApprovalRequests } from "./detach";

const showSignalsEvent = "stock-copilot:show-signals";
const spotlightMillis = 4000;

export const showSignalCards = (): void => {
  document.dispatchEvent(new Event(showSignalsEvent));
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
  show: (panel: "signals") => void,
): void => {
  useSignalCardRequests(
    useCallback((): void => {
      show("signals");
    }, [show]),
  );
};

type Spotlight =
  | { readonly kind: "none" }
  | { readonly kind: "lit"; readonly proposal: EntityId };

const unlit: Spotlight = { kind: "none" };

const spotlightOptions = queryOptions({
  queryKey: ["signal-spotlight"],
  queryFn: (): Promise<Spotlight> => Promise.resolve(unlit),
  enabled: false,
  staleTime: Infinity,
  gcTime: Infinity,
});

const lit = (proposal: EntityId): Spotlight => ({ kind: "lit", proposal });

const revealMargin = 16;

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
  useEffect(
    () =>
      subscribeApprovalRequests((proposal): void => {
        client.setQueryData(spotlightOptions.queryKey, lit(proposal));
      }),
    [client],
  );
};

export const useSignalSpotlight = (): EntityId | undefined => {
  const client = useQueryClient();
  const { data } = useQuery(spotlightOptions);
  useEffect(() => {
    if (data?.kind !== "lit") return undefined;
    const frame = requestAnimationFrame(revealSpotlight);
    const timer = setTimeout((): void => {
      client.setQueryData(spotlightOptions.queryKey, unlit);
    }, spotlightMillis);
    return (): void => {
      cancelAnimationFrame(frame);
      clearTimeout(timer);
    };
  }, [client, data]);
  return data?.kind === "lit" ? data.proposal : undefined;
};
