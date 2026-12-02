import type { ReactElement } from "react";
import { Card, Text } from "../../../shared/ds";
import type { BriefingSummary } from "../../../shared/ipc";
import type { ExternalUrl } from "../../../shared/lib";
import { briefingText } from "../messages";
import type { BriefingActivity } from "../model/activity";
import { Body, Stamp, Updating } from "./BriefingReader";
import type { BriefingLayout } from "./BriefingView";

export const Empty = (props: {
  readonly layout: BriefingLayout;
  readonly activity: BriefingActivity;
}): ReactElement => (
  <Card
    title={briefingText("emptyTitle", "ko")}
    layout={props.layout}
    meta={props.activity === "updating" ? <Updating /> : undefined}
  >
    <Text variant="body-sm" tone="ink-muted">
      {briefingText("emptyBody", "ko")}
    </Text>
  </Card>
);

export const Summary = (props: {
  readonly latest: BriefingSummary;
  readonly activity: BriefingActivity;
  readonly layout: BriefingLayout;
  readonly openSource: (url: ExternalUrl) => void;
  readonly open: () => void;
}): ReactElement => (
  <Card
    title={briefingText(props.latest.kind, "ko")}
    meta={<Stamp briefing={props.latest} activity={props.activity} />}
    layout={props.layout}
    actions={{
      label: briefingText("openBriefing", "ko"),
      onPress: props.open,
    }}
  >
    {props.latest.outcome.kind === "completed" ? (
      <Body
        briefing={props.latest}
        onOpenSource={props.openSource}
        presentation="dashboard"
      />
    ) : (
      <Text>{briefingText(props.latest.outcome.reason, "ko")}</Text>
    )}
  </Card>
);
