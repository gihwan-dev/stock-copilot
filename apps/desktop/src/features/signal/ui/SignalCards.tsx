import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState, type ReactElement } from "react";
import {
  Button,
  Card,
  DataText,
  Divider,
  Inline,
  Skeleton,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type {
  OrderRequestOutcome,
  ScreenSources,
  SignalCardView,
  SignalWatchCardView,
} from "../../../shared/ipc";
import { queryKeys, type EntityId, type InputValue } from "../../../shared/lib";
import { detach, useSignalSpotlight } from "../../../shared/platform";
import { signalText } from "../messages";
import { OutcomeNotice } from "./OutcomeNotice";
import { skipCard, useSignals } from "../model/signals";
import { Facts, KeyFacts, Reasons } from "./SignalDetails";
import { WatchSignalCard } from "./WatchSignalCard";
import { Actions, type SignalHandlers } from "./SignalActions";

const SignalCard = (props: {
  readonly card: SignalCardView;
  readonly handlers: SignalHandlers;
  readonly spotlight: EntityId | undefined;
}): ReactElement => {
  const outcome = props.handlers.outcomeOf(props.card.id);
  const lit =
    props.card.proposal !== undefined &&
    props.card.proposal === props.spotlight;
  return (
    <Stack
      gap="space-3"
      emphasis={lit ? "spotlight" : "plain"}
      context={{ label: props.card.name, scopeKind: "item" }}
    >
      <Text variant="label">
        {props.card.market === "closed"
          ? signalText("marketClosed", "ko")
          : signalText(props.card.direction, "ko")}
      </Text>
      <Stack gap="space-3">
        <Inline gap="space-2" align="center" wrap="wrap">
          <DataText value={props.card.name} />
          <DataText value={props.card.ticker} variant="code" />
        </Inline>
        {props.card.market === "closed" ? (
          <Text variant="body-sm" tone="ink-muted">
            {signalText("marketClosedBody", "ko")}
          </Text>
        ) : (
          []
        )}
        <KeyFacts card={props.card} />
        <Reasons card={props.card} />
        <Actions card={props.card} handlers={props.handlers} />
        <OutcomeNotice outcome={outcome} />
        <Facts card={props.card} />
      </Stack>
    </Stack>
  );
};

type SignalActions = Pick<
  ScreenSources,
  "signals" | "requestOrderApproval" | "skipSignal" | "skipSignalOccurrence"
>;

type CardOutcome = {
  readonly outcome: OrderRequestOutcome;
  readonly proposal: EntityId;
};

const useHandlers = (sources: SignalActions): SignalHandlers => {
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
    outcomeOf: (card) => outcomes.get(card)?.outcome,
    pendingProposal: (card): EntityId | undefined => {
      const result = outcomes.get(card);
      return result?.outcome === "outcome-unknown"
        ? result.proposal
        : undefined;
    },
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

export const SignalCards = (props: {
  readonly sources: SignalActions;
  readonly footer: ReactElement;
  readonly onOpenOrders?: (() => void) | undefined;
}): ReactElement => {
  const signals = useSignals(props.sources.signals);
  const handlers = useHandlers(props.sources);
  return (
    <Card
      title={signalText("title", "ko")}
      layout="flow"
      meta={
        signals.evaluatedAt === undefined ? undefined : (
          <TimestampText value={signals.evaluatedAt} />
        )
      }
      activity={{
        phase: signals.phase,
        label: signalText("refreshing", "ko"),
      }}
      actions={
        props.onOpenOrders === undefined
          ? undefined
          : {
              label: signalText("openOrders", "ko"),
              onPress: props.onOpenOrders,
            }
      }
    >
      <SignalList signals={signals} handlers={handlers} />
      {props.footer}
    </Card>
  );
};

const SignalItems = (props: {
  readonly cards: readonly SignalCardView[];
  readonly watchCards: readonly SignalWatchCardView[];
  readonly handlers: SignalHandlers;
}): ReactElement => {
  const spotlight = useSignalSpotlight(props.cards);
  return (
    <Stack gap="space-4">
      {props.cards.flatMap((card, index): readonly ReactElement[] => [
        ...(index === 0 ? [] : [<Divider key={`${card.id}-divider`} />]),
        <SignalCard
          key={card.id}
          card={card}
          handlers={props.handlers}
          spotlight={spotlight}
        />,
      ])}
      {props.watchCards.flatMap((watch, index): readonly ReactElement[] => [
        ...(props.cards.length === 0 && index === 0
          ? []
          : [<Divider key={`${watch.id}-watch-divider`} />]),
        <WatchSignalCard key={`${watch.id}-watch`} card={watch} />,
      ])}
    </Stack>
  );
};

const SignalList = (props: {
  readonly signals: ReturnType<typeof useSignals>;
  readonly handlers: SignalHandlers;
}): ReactElement => {
  const signals = props.signals;
  switch (signals.view.status) {
    case "loading":
      return (
        <Stack gap="space-2">
          <Text variant="body-sm" tone="ink-muted">
            {signalText("loading", "ko")}
          </Text>
          <Skeleton variant="text" lines={3} />
        </Stack>
      );
    case "empty":
      return (
        <Stack gap="space-1">
          <Text variant="body-sm">{signalText("emptyTitle", "ko")}</Text>
          <Text variant="body-sm" tone="ink-muted">
            {signalText("emptyBody", "ko")}
          </Text>
        </Stack>
      );
    case "error":
      return (
        <Inline gap="space-2" align="center">
          <Text variant="body-sm">{signalText("errorTitle", "ko")}</Text>
          <Button variant="ghost" onClick={signals.retry}>
            {signalText("retry", "ko")}
          </Button>
        </Inline>
      );
    case "ready":
      return (
        <SignalItems
          cards={signals.view.data.cards}
          watchCards={signals.view.data.watchCards ?? []}
          handlers={props.handlers}
        />
      );
  }
};
