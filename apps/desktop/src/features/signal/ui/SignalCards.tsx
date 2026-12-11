import type { ReactElement } from "react";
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
import type { SignalCardView, SignalWatchCardView } from "../../../shared/ipc";
import type { EntityId } from "../../../shared/lib";
import { useSignalSpotlight } from "../../../shared/platform";
import { signalText } from "../messages";
import { OutcomeNotice } from "./OutcomeNotice";
import { useSignals } from "../model/signals";
import { Facts, KeyFacts, Reasons } from "./SignalDetails";
import { WatchSignalCard } from "./WatchSignalCard";
import { Actions, type SignalHandlers } from "./SignalActions";

import { useHandlers, type SignalActions } from "./useSignalHandlers";

const SignalCard = (props: {
  readonly card: SignalCardView;
  readonly handlers: SignalHandlers;
  readonly spotlight: EntityId | undefined;
}): ReactElement => {
  const outcome = props.handlers.outcomeOf(props.card);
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
        <Facts card={props.card} />
        <OutcomeNotice outcome={outcome} />
      </Stack>
    </Stack>
  );
};

export const SignalsStamp = (props: {
  readonly sources: SignalActions;
}): ReactElement | null => {
  const evaluatedAt = useSignals(props.sources.signals).evaluatedAt;
  return evaluatedAt === undefined ? null : (
    <Inline gap="space-1" align="center">
      <Text variant="caption">{signalText("evaluatedAtTag", "ko")}</Text>
      <TimestampText value={evaluatedAt} />
    </Inline>
  );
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
      lead="frame"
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
