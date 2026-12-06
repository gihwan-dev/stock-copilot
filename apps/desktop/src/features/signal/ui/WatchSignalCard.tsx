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
import { signalText } from "../messages";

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
      <DataText value={props.card.counterargumentFirst} />
    </Stack>
  );
  return (
    <Stack gap="space-2">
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
      <DataText value={props.card.headlineSummary} />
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
