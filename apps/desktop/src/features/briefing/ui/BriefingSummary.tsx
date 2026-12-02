import type { ReactElement } from "react";
import { Card, Stack, Text } from "../../../shared/ds";
import type { BriefingSummary } from "../../../shared/ipc";
import type { ExternalUrl } from "../../../shared/lib";
import { briefingText } from "../messages";
import type { BriefingActivity } from "../model/activity";
import type { BriefingRun } from "../model/runs";
import { Body, Stamp, Updating } from "./BriefingReader";
import { RunControl, runVisibility } from "./BriefingRun";
import type { BriefingLayout } from "./BriefingView";

const WithRun = (props: {
  readonly run: BriefingRun | undefined;
  readonly children: ReactElement;
}): ReactElement =>
  runVisibility(props.run) === "shown" ? (
    <Stack gap="space-3">
      {[
        <Stack key="body" gap="space-1">
          {[props.children]}
        </Stack>,
        <RunControl key="run" run={props.run} />,
      ]}
    </Stack>
  ) : (
    props.children
  );

export const Empty = (props: {
  readonly layout: BriefingLayout;
  readonly activity: BriefingActivity;
  readonly run?: BriefingRun | undefined;
}): ReactElement => (
  <Card
    title={briefingText("emptyTitle", "ko")}
    layout={props.layout}
    meta={props.activity === "updating" ? <Updating /> : undefined}
  >
    <WithRun run={props.run}>
      <Text variant="body-sm" tone="ink-muted">
        {briefingText("emptyBody", "ko")}
      </Text>
    </WithRun>
  </Card>
);

export const Summary = (props: {
  readonly latest: BriefingSummary;
  readonly activity: BriefingActivity;
  readonly layout: BriefingLayout;
  readonly openSource: (url: ExternalUrl) => void;
  readonly open: () => void;
  readonly run?: BriefingRun | undefined;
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
    <WithRun run={props.run}>
      {props.latest.outcome.kind === "completed" ? (
        <Body
          briefing={props.latest}
          onOpenSource={props.openSource}
          presentation="dashboard"
        />
      ) : (
        <Text>{briefingText(props.latest.outcome.reason, "ko")}</Text>
      )}
    </WithRun>
  </Card>
);
