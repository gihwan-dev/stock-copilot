import type { ReactElement } from "react";
import {
  Badge,
  DataText,
  Disclosure,
  Inline,
  Stack,
  Text,
} from "../../../shared/ds";
import type {
  SampleReadinessView,
  SignalWatchCardView,
  SignalWatchStateView,
} from "../../../shared/ipc";
import type { FreeText, UiText } from "../../../shared/lib";
import { signalText, type SignalMessageKey } from "../messages";

const watchStateBadge = (
  state: SignalWatchStateView,
): {
  readonly label: UiText;
  readonly tone: "neutral" | "primary" | "alert";
} => {
  switch (state) {
    case "near_threshold":
      return { label: signalText("watchNearThreshold", "ko"), tone: "alert" };
    case "market_closed_standby":
      return { label: signalText("watchStandby", "ko"), tone: "neutral" };
    case "signal_active":
      return { label: signalText("watchActive", "ko"), tone: "primary" };
    case "watch_neutral":
      return { label: signalText("watchNeutral", "ko"), tone: "neutral" };
  }
};

const readinessLabel = (stage: SampleReadinessView): UiText => {
  switch (stage) {
    case "cold":
      return signalText("sampleCold", "ko");
    case "warming":
      return signalText("sampleWarming", "ko");
    case "mature":
      return signalText("sampleMature", "ko");
  }
};

const heldHeadlineKeys = {
  near_threshold: "heldNearHeadline",
  market_closed_standby: "heldStandbyHeadline",
  signal_active: "heldActiveHeadline",
  watch_neutral: "heldNeutralHeadline",
} as const satisfies Record<SignalWatchStateView, SignalMessageKey>;

const heldCounterKeys = {
  near_threshold: "heldNearCounter",
  market_closed_standby: "heldStandbyCounter",
  signal_active: "heldActiveCounter",
  watch_neutral: "heldNeutralCounter",
} as const satisfies Record<SignalWatchStateView, SignalMessageKey>;

const unheldCounterKeys = {
  near_threshold: "unheldNearCounter",
  market_closed_standby: "unheldStandbyCounter",
  signal_active: "unheldActiveCounter",
  watch_neutral: "unheldNeutralCounter",
} as const satisfies Record<SignalWatchStateView, SignalMessageKey>;

const heldHeadline = (card: SignalWatchCardView): UiText =>
  signalText(
    card.stopLine === undefined
      ? "heldNoStopHeadline"
      : heldHeadlineKeys[card.watchState],
    "ko",
  );

const fallbackCounter = (card: SignalWatchCardView): UiText => {
  if (card.direction === "buy")
    return signalText(unheldCounterKeys[card.watchState], "ko");
  return signalText(
    card.stopLine === undefined
      ? "heldNoStopCounter"
      : heldCounterKeys[card.watchState],
    "ko",
  );
};

const WatchHeadline = (props: {
  readonly card: SignalWatchCardView;
}): ReactElement =>
  props.card.direction === "sell" ? (
    <Text variant="body">{heldHeadline(props.card)}</Text>
  ) : (
    <Inline gap="space-1" align="center">
      <Text variant="body">{signalText("buyMetPrefix", "ko")}</Text>
      <DataText value={props.card.metCount} variant="emphasis" />
      <Text variant="body">{signalText("buyMetSuffix", "ko")}</Text>
    </Inline>
  );

const CounterText = (props: {
  readonly card: SignalWatchCardView;
}): ReactElement =>
  props.card.aiCounterargument === undefined ? (
    <Text variant="body-sm">{fallbackCounter(props.card)}</Text>
  ) : (
    <DataText value={props.card.aiCounterargument} />
  );

const MetricPair = (props: {
  readonly label: UiText;
  readonly value: FreeText | undefined;
}): ReactElement =>
  props.value === undefined ? (
    <>{[]}</>
  ) : (
    <Inline gap="space-1" align="center">
      <Text variant="body-sm" tone="ink-muted">
        {props.label}
      </Text>
      <DataText value={props.value} />
    </Inline>
  );

const WatchMetricsRow = (props: {
  readonly card: SignalWatchCardView;
}): ReactElement => (
  <Inline gap="space-2" align="center" wrap="wrap">
    <MetricPair
      label={signalText("price", "ko")}
      value={props.card.priceLabel}
    />
    <MetricPair
      label={signalText("trailingStopLine", "ko")}
      value={props.card.stopLineLabel}
    />
    <MetricPair
      label={signalText("stopMarginLabel", "ko")}
      value={props.card.stopMarginPct}
    />
    <MetricPair
      label={signalText("shortfallLabel", "ko")}
      value={props.card.shortfallPct}
    />
  </Inline>
);

const WatchProbabilityBlock = (props: {
  readonly card: SignalWatchCardView;
}): ReactElement =>
  props.card.cappedProbability === undefined ? (
    <Badge tone="neutral">{readinessLabel(props.card.sampleReadiness)}</Badge>
  ) : (
    <Stack gap="space-1">
      <Inline gap="space-2" align="center" wrap="wrap">
        <Text variant="body-sm" tone="ink-muted">
          {signalText("gaugeLabel", "ko")}
        </Text>
        <DataText value={props.card.cappedProbability} variant="emphasis" />
        <Text variant="body-sm">{signalText("percentSuffix", "ko")}</Text>
        <Badge tone="neutral">
          {readinessLabel(props.card.sampleReadiness)}
        </Badge>
      </Inline>
      {props.card.capFlag === "capped_seventy" ? (
        <Text variant="caption" tone="ink-muted">
          {signalText("capNotice", "ko")}
        </Text>
      ) : (
        []
      )}
      <MetricPair
        label={signalText("baseDeltaLabel", "ko")}
        value={props.card.deltaVsBasePp}
      />
      {props.card.naturalHitsLabel === undefined ? (
        []
      ) : (
        <Inline gap="space-1" align="center" wrap="wrap">
          <Text variant="body-sm" tone="ink-muted">
            {signalText("naturalFreqPrefix", "ko")}
          </Text>
          <DataText value={props.card.naturalHitsLabel} variant="emphasis" />
          <Text variant="body-sm" tone="ink-muted">
            {signalText("naturalFreqSuffix", "ko")}
          </Text>
        </Inline>
      )}
    </Stack>
  );

export const WatchSignalCard = (props: {
  readonly card: SignalWatchCardView;
}): ReactElement => {
  const badge = watchStateBadge(props.card.watchState);
  const counterBlock = (
    <Stack gap="space-1">
      <Text variant="label" tone="ink-muted">
        {signalText("counterFirstTitle", "ko")}
      </Text>
      <CounterText card={props.card} />
    </Stack>
  );
  return (
    <Stack
      gap="space-2"
      context={{ label: props.card.name, scopeKind: "item" }}
    >
      <Inline gap="space-2" align="center" wrap="wrap">
        <Badge tone={badge.tone}>{badge.label}</Badge>
        <Badge tone="neutral">
          {props.card.origin === "holding"
            ? signalText("watchHoldingOrigin", "ko")
            : signalText("watchCandidateOrigin", "ko")}
        </Badge>
        <DataText value={props.card.name} variant="emphasis" />
        <DataText value={props.card.ticker} variant="code" />
      </Inline>
      {props.card.watchState === "near_threshold" ? counterBlock : []}
      <WatchHeadline card={props.card} />
      <WatchMetricsRow card={props.card} />
      <WatchProbabilityBlock card={props.card} />
      {props.card.watchState === "near_threshold" ? (
        []
      ) : (
        <Disclosure title={signalText("counterargument", "ko")}>
          {counterBlock}
        </Disclosure>
      )}
    </Stack>
  );
};
