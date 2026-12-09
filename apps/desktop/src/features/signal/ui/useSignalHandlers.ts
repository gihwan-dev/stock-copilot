import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type {
  OrderRequestOutcome,
  ScreenSources,
  SignalCardView,
} from "../../../shared/ipc";
import { queryKeys, type EntityId, type InputValue } from "../../../shared/lib";
import { detach } from "../../../shared/platform";
import { skipCard } from "../model/signals";
import type { SignalHandlers } from "./SignalActions";
export type SignalActions = Pick<
  ScreenSources,
  "signals" | "requestOrderApproval" | "skipSignal" | "skipSignalOccurrence"
>;

type CardOutcome = {
  readonly outcome: OrderRequestOutcome;
  readonly proposal: EntityId;
};

const receiptState = (
  outcomes: ReadonlyMap<EntityId, CardOutcome>,
): Pick<SignalHandlers, "outcomeOf" | "pendingProposal"> => ({
  outcomeOf: (card): OrderRequestOutcome | undefined => {
    const local = outcomes.get(card.id)?.outcome;
    if (card.unknownProposal !== undefined && card.unknownProposal !== null)
      return "outcome-unknown";
    if (card.unknownProposal === null && local === "outcome-unknown")
      return undefined;
    return local;
  },
  pendingProposal: (card): EntityId | undefined => {
    if (card.unknownProposal !== undefined)
      return card.unknownProposal ?? undefined;
    const result = outcomes.get(card.id);
    return result?.outcome === "outcome-unknown" ? result.proposal : undefined;
  },
});

export const useHandlers = (sources: SignalActions): SignalHandlers => {
  const client = useQueryClient();
  const refresh = (): void => {
    detach({ kind: "invalidate-queries", client, keys: [queryKeys.signals] });
  };
  const [outcomes, setOutcomes] = useState<ReadonlyMap<EntityId, CardOutcome>>(
    () => new Map(),
  );
  const approval = useMutation({
    mutationFn: (input: {
      readonly card: EntityId;
      readonly proposal: EntityId;
      readonly action?: "retry-unknown";
    }) =>
      input.action === undefined
        ? sources.requestOrderApproval(input.proposal)
        : sources.requestOrderApproval(input.proposal, input.action),
    onSuccess: (result, input): void => {
      const failure =
        input.action === "retry-unknown" ? "outcome-unknown" : "other";
      const outcome: OrderRequestOutcome =
        result.kind === "ok" ? result.value : failure;
      setOutcomes(
        (previous) =>
          new Map([
            ...previous,
            [input.card, { outcome, proposal: input.proposal }],
          ]),
      );
    },
    onSettled: refresh,
  });
  const skip = useMutation({
    mutationFn: (input: {
      readonly card: SignalCardView;
      readonly reason: InputValue;
    }) => skipCard(sources, input.card, input.reason),
    onSettled: refresh,
  });
  return {
    ...receiptState(outcomes),
    onRequestApproval: (card, proposal, action): void => {
      approval.mutate({
        card,
        proposal,
        ...(action === undefined ? {} : { action }),
      });
    },
    onSkip: (card, reason): void => {
      skip.mutate({ card, reason });
    },
  };
};
