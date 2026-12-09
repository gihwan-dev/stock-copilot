import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  retryRefetchPhase,
  toScreenState,
  type ScreenSources,
  type ScreenState,
  type SignalCardView,
  type SignalSource,
  type SignalsView,
} from "../../../shared/ipc";
import {
  queryKeys,
  screenKeys,
  type EntityId,
  type InputValue,
  type Timestamp,
} from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export const skipCard = (
  sources: Pick<ScreenSources, "skipSignal" | "skipSignalOccurrence">,
  card: SignalCardView,
  reason: InputValue,
): ReturnType<ScreenSources["skipSignal"]> =>
  card.snapshot === undefined
    ? sources.skipSignal(card.id, reason)
    : sources.skipSignalOccurrence(card.id, card.snapshot, reason);

export type SourceNotice = "none" | "external-only";

export const countedSources = (
  sources: readonly SignalSource[],
): readonly SignalSource[] =>
  sources.flatMap((source): readonly SignalSource[] =>
    source.kind === "tool" ? [] : [source],
  );

export const sourceNotice = (
  sources: readonly SignalSource[],
): SourceNotice | "with-tool-data" => {
  const counted = countedSources(sources);
  if (counted.length === 0) return "none";
  return counted.length === sources.length ? "external-only" : "with-tool-data";
};

export type CardAction =
  | { readonly kind: "market-closed" }
  | { readonly kind: "no-order" }
  | { readonly kind: "zero-quantity" }
  | { readonly kind: "switch-off" }
  | { readonly kind: "order"; readonly proposal: EntityId };

export const cardAction = (
  card: SignalCardView,
  pending?: EntityId,
): CardAction => {
  if (pending !== undefined)
    return card.orderSwitch === "off"
      ? { kind: "switch-off" }
      : { kind: "order", proposal: pending };
  if (card.market === "closed") return { kind: "market-closed" };
  if (card.sizing.kind === "zero") return { kind: "zero-quantity" };
  if (card.proposal === undefined) return { kind: "no-order" };
  if (card.orderSwitch === "off") return { kind: "switch-off" };
  return { kind: "order", proposal: card.proposal };
};

export type SignalRefetchPhase = "idle" | "fetching";

export const useSignals = (
  load: ScreenSources["signals"],
): {
  readonly view: ScreenState<SignalsView>;
  readonly evaluatedAt: Timestamp | undefined;
  readonly phase: SignalRefetchPhase;
  readonly retry: () => void;
} => {
  const client = useQueryClient();
  const query = useQuery({ queryKey: screenKeys.signals, queryFn: load });
  return {
    view: toScreenState(query.data, (data) =>
      data.cards.length === 0 &&
      (data.watchCards === undefined || data.watchCards.length === 0)
        ? "empty"
        : "filled",
    ),
    evaluatedAt:
      query.data?.kind === "ok" ? query.data.value.evaluatedAt : undefined,
    phase: retryRefetchPhase(query.fetchStatus, query.data),
    retry: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: [queryKeys.signals],
      });
    },
  };
};
