import { useState, type ReactElement } from "react";
import { Icon, Text } from "../../../shared/ds";
import type { MarketLinkState } from "../../../shared/ipc";
import type { Timestamp, UiText } from "../../../shared/lib";
import { telemetryText } from "../messages";
import {
  useLiveTelemetry,
  type LiveTelemetryLoad,
  type LiveTelemetryState,
} from "../model/telemetry";
import {
  TelemetryOverlayContent,
  type TelemetryOverlayProps,
} from "./TelemetryOverlay";

export type LiveTelemetryHeaderOverlay = {
  readonly label: UiText;
  readonly trigger: ReactElement;
  readonly content: ReactElement<TelemetryOverlayProps>;
  readonly visibility: "open" | "closed";
  readonly onChange: (value: "open" | "closed") => void;
};

type TriggerVisual = {
  readonly icon: "plug" | "refresh-cw" | "clock" | "circle-alert";
  readonly tone: "ink" | "ink-muted" | "primary" | "alert";
  readonly label: UiText;
};

const linkVisual = (link: MarketLinkState): TriggerVisual => {
  switch (link) {
    case "stream-connected":
      return {
        icon: "plug",
        tone: "ink",
        label: telemetryText("link.stream-connected", "ko"),
      };
    case "stream-reconnecting":
      return {
        icon: "refresh-cw",
        tone: "alert",
        label: telemetryText("link.stream-reconnecting", "ko"),
      };
    case "polling":
      return {
        icon: "clock",
        tone: "ink",
        label: telemetryText("link.polling", "ko"),
      };
    case "market-closed":
      return {
        icon: "clock",
        tone: "ink-muted",
        label: telemetryText("link.market-closed", "ko"),
      };
    case "disconnected":
      return {
        icon: "circle-alert",
        tone: "alert",
        label: telemetryText("link.disconnected", "ko"),
      };
  }
};

const resolveVisual = (state: LiveTelemetryState): TriggerVisual => {
  const firstTask = state.view?.activeTasks.at(0);
  if (firstTask !== undefined) {
    return {
      icon: "refresh-cw",
      tone: "primary",
      label: telemetryText(`task.${firstTask.kind}`, "ko"),
    };
  }
  if (
    state.fetchPhase === "fetching" ||
    (state.view === undefined && state.loading === "loading")
  ) {
    return {
      icon: "refresh-cw",
      tone: "primary",
      label: telemetryText("fetching.generic", "ko"),
    };
  }
  return linkVisual(state.view?.marketLink ?? "disconnected");
};

const TriggerBody = (props: {
  readonly visual: TriggerVisual;
}): ReactElement => (
  <>
    <Icon name={props.visual.icon} size="icon-sm" />
    <Text as="span" variant="label" tone={props.visual.tone}>
      {props.visual.label}
    </Text>
    <Icon name="chevron-down" size="icon-sm" />
  </>
);

export const useLiveTelemetryHeaderOverlay = (
  onOpenStatus: () => void,
  load?: LiveTelemetryLoad,
): {
  readonly headerOverlay: LiveTelemetryHeaderOverlay;
  readonly serverNow: Timestamp | undefined;
} => {
  const [visibility, setVisibility] = useState<"open" | "closed">("closed");
  const telemetry = useLiveTelemetry(load);
  const visual = resolveVisual(telemetry);
  const handleOpenStatus = (): void => {
    setVisibility("closed");
    onOpenStatus();
  };
  return {
    serverNow: telemetry.serverNow,
    headerOverlay: {
      label: telemetryText("overlayLabel", "ko"),
      trigger: <TriggerBody visual={visual} />,
      content: (
        <TelemetryOverlayContent
          view={telemetry.view}
          fetchPhase={telemetry.fetchPhase}
          onRefresh={telemetry.refreshNow}
          onOpenStatus={handleOpenStatus}
        />
      ),
      visibility,
      onChange: setVisibility,
    },
  };
};
