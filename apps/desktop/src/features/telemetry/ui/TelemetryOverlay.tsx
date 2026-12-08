import type { ReactElement } from "react";
import {
  Badge,
  Button,
  DataText,
  Divider,
  Inline,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type {
  LiveTelemetryView,
  MarketLinkState,
  TelemetryChannel,
  TelemetryChannelId,
  TelemetryHealth,
  TelemetryTask,
} from "../../../shared/ipc";
import { telemetryText } from "../messages";
import type { FetchPhase } from "../model/telemetry";

type BadgeTone = "neutral" | "primary" | "alert";

const linkTone = (link: MarketLinkState): BadgeTone => {
  switch (link) {
    case "stream-connected":
    case "polling":
      return "primary";
    case "stream-reconnecting":
    case "disconnected":
      return "alert";
    case "market-closed":
      return "neutral";
  }
};

const healthTone = (health: TelemetryHealth): BadgeTone => {
  switch (health) {
    case "live":
    case "active":
      return "primary";
    case "error":
      return "alert";
    case "idle":
    case "closed":
      return "neutral";
  }
};

const channelFreshness = (id: TelemetryChannelId): "market" | "record" =>
  id === "toss-quote" || id === "account-sync" || id === "exchange-rate"
    ? "market"
    : "record";

const MarketBadges = (props: {
  readonly view: LiveTelemetryView | undefined;
}): ReactElement | null => {
  if (props.view === undefined) return null;
  const krOpen = props.view.krMarket === "open";
  const usOpen = props.view.usMarket === "open";
  return (
    <>
      <Badge tone={krOpen ? "primary" : "neutral"}>
        {telemetryText(krOpen ? "market.krOpen" : "market.krClosed", "ko")}
      </Badge>
      <Badge tone={usOpen ? "primary" : "neutral"}>
        {telemetryText(usOpen ? "market.usOpen" : "market.usClosed", "ko")}
      </Badge>
    </>
  );
};

const SummaryRow = (props: {
  readonly view: LiveTelemetryView | undefined;
  readonly fetchPhase: FetchPhase;
  readonly onRefresh: () => void;
}): ReactElement => {
  const link: MarketLinkState = props.view?.marketLink ?? "disconnected";
  return (
    <Inline gap="space-2" align="center" justify="between" wrap="wrap">
      <Inline gap="space-1" align="center" wrap="wrap">
        <Badge tone={linkTone(link)}>
          {telemetryText(`linkBadge.${link}`, "ko")}
        </Badge>
        {props.view === undefined ? [] : <MarketBadges view={props.view} />}
      </Inline>
      <Button
        variant="secondary"
        size="control-height-sm"
        onClick={props.onRefresh}
      >
        {telemetryText(
          props.fetchPhase === "fetching" ? "refreshingNow" : "refreshNow",
          "ko",
        )}
      </Button>
    </Inline>
  );
};

const CheckedRow = (props: {
  readonly view: LiveTelemetryView | undefined;
}): ReactElement => {
  const checkedAt = props.view?.lastCheckedAt ?? props.view?.serverNow;
  return (
    <Inline gap="space-2" align="center" wrap="wrap">
      <Text variant="caption" tone="ink-muted">
        {telemetryText("lastChecked", "ko")}
      </Text>
      {checkedAt === undefined ? (
        <Text variant="caption" tone="ink-subtle">
          {telemetryText("notCheckedYet", "ko")}
        </Text>
      ) : (
        <TimestampText value={checkedAt} freshness="record" />
      )}
    </Inline>
  );
};

const ActiveTasksSection = (props: {
  readonly tasks: readonly TelemetryTask[];
}): ReactElement => (
  <Stack gap="space-1">
    <Text variant="caption" tone="ink-muted">
      {telemetryText("activeTasksTitle", "ko")}
    </Text>
    {props.tasks.length === 0 ? (
      <Text variant="caption" tone="ink-subtle">
        {telemetryText("activeTasksEmpty", "ko")}
      </Text>
    ) : (
      <Stack gap="space-1">
        {props.tasks.map((task): ReactElement => (
          <Inline
            key={`${task.kind}-${task.detail ?? "active"}`}
            gap="space-2"
            align="center"
            wrap="wrap"
          >
            <Badge tone="primary">
              {telemetryText(`task.${task.kind}`, "ko")}
            </Badge>
            {task.detail === undefined ? (
              []
            ) : (
              <DataText value={task.detail} variant="caption" />
            )}
          </Inline>
        ))}
      </Stack>
    )}
  </Stack>
);

const ChannelRow = (props: {
  readonly channel: TelemetryChannel;
}): ReactElement => (
  <Inline gap="space-2" align="center" justify="between" wrap="wrap">
    <Inline gap="space-1" align="center" wrap="wrap">
      <Text as="span" variant="body-sm">
        {telemetryText(`channel.${props.channel.id}`, "ko")}
      </Text>
      <Badge tone="neutral">
        {telemetryText(`transport.${props.channel.transport}`, "ko")}
      </Badge>
    </Inline>
    <Inline gap="space-2" align="center" wrap="wrap">
      <Badge tone={healthTone(props.channel.health)}>
        {telemetryText(`health.${props.channel.health}`, "ko")}
      </Badge>
      {props.channel.lastReceivedAt === undefined ? (
        <Text as="span" variant="caption" tone="ink-subtle">
          {telemetryText("noReceivedYet", "ko")}
        </Text>
      ) : (
        <TimestampText
          value={props.channel.lastReceivedAt}
          freshness={channelFreshness(props.channel.id)}
        />
      )}
    </Inline>
  </Inline>
);

const ChannelsSection = (props: {
  readonly channels: readonly TelemetryChannel[];
}): ReactElement => (
  <Stack gap="space-2">
    <Text variant="caption" tone="ink-muted">
      {telemetryText("channelsTitle", "ko")}
    </Text>
    {props.channels.length === 0 ? (
      <Text variant="caption" tone="ink-subtle">
        {telemetryText("noReceivedYet", "ko")}
      </Text>
    ) : (
      <Stack gap="space-2">
        {props.channels.map((channel): ReactElement => (
          <ChannelRow key={channel.id} channel={channel} />
        ))}
      </Stack>
    )}
  </Stack>
);

export type TelemetryOverlayProps = {
  readonly view: LiveTelemetryView | undefined;
  readonly fetchPhase: FetchPhase;
  readonly onRefresh: () => void;
  readonly onOpenStatus: () => void;
};

export const TelemetryOverlayContent = (
  props: TelemetryOverlayProps,
): ReactElement => (
  <Stack gap="space-3">
    <SummaryRow
      view={props.view}
      fetchPhase={props.fetchPhase}
      onRefresh={props.onRefresh}
    />
    <CheckedRow view={props.view} />
    <Divider />
    <ActiveTasksSection tasks={props.view?.activeTasks ?? []} />
    <Divider />
    <ChannelsSection channels={props.view?.channels ?? []} />
    <Divider />
    <Inline justify="end" align="center">
      <Button
        variant="ghost"
        size="control-height-sm"
        onClick={props.onOpenStatus}
      >
        {telemetryText("openStatus", "ko")}
      </Button>
    </Inline>
  </Stack>
);
