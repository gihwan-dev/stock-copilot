import type { ReactElement } from "react";
import { Card, EmptyState, Page, Skeleton, Stack } from "../../../shared/ds";
import type { ScreenSources } from "../../../shared/ipc";
import type { EntityId, UiText } from "../../../shared/lib";
import { briefingText } from "../messages";
import { useBriefings, useOpenSource } from "../model/briefings";
import { BriefingView } from "./BriefingView";

type Load = ScreenSources["briefings"];

type HeaderOverlay = {
  readonly label: UiText;
  readonly icon?: "plug" | "refresh-cw" | "clock" | "circle-alert" | undefined;
  readonly trigger: ReactElement;
  readonly content: ReactElement;
  readonly visibility: "open" | "closed";
  readonly onChange: (value: "open" | "closed") => void;
};

const HistoryBody = (props: {
  readonly load: Load;
  readonly onOpenInstrument: ((symbol: EntityId) => void) | undefined;
}): ReactElement => {
  const briefings = useBriefings(props.load, "past");
  const openSource = useOpenSource();
  switch (briefings.view.status) {
    case "loading":
      return (
        <Card title={briefingText("loadingTitle", "ko")}>
          <Skeleton variant="text" lines={3} />
        </Card>
      );
    case "empty":
      return (
        <EmptyState title={briefingText("historyEmptyTitle", "ko")}>
          {briefingText("historyEmptyBody", "ko")}
        </EmptyState>
      );
    case "error":
      return (
        <Card
          title={briefingText("errorTitle", "ko")}
          activity={{
            phase: briefings.phase,
            label: briefingText("refreshing", "ko"),
          }}
          actions={{
            label: briefingText("retry", "ko"),
            onPress: briefings.retry,
          }}
        >
          <Stack gap="space-1">{[]}</Stack>
        </Card>
      );
    case "ready":
      return (
        <Stack gap="space-4">
          {briefings.view.data.past.map((briefing): ReactElement => (
            <BriefingView
              key={briefing.id}
              briefing={briefing}
              freshness="record"
              refetchPhase={briefings.phase}
              onOpenSource={openSource}
              onOpenHistory={undefined}
              onOpenInstrument={props.onOpenInstrument}
            />
          ))}
        </Stack>
      );
  }
};

export const BriefingHistoryScreen = (props: {
  readonly load: Load;
  readonly headerOverlay?: HeaderOverlay | undefined;
  readonly onBack: () => void;
  readonly onOpenInstrument?: (symbol: EntityId) => void;
}): ReactElement => (
  <Page
    title={briefingText("historyTitle", "ko")}
    headerOverlay={props.headerOverlay}
    actions={{
      label: briefingText("backToHome", "ko"),
      onPress: props.onBack,
    }}
  >
    <HistoryBody load={props.load} onOpenInstrument={props.onOpenInstrument} />
  </Page>
);
