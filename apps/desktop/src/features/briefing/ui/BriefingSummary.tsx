import type { ReactElement } from "react";
import { Badge, Card, Divider, Inline, Stack, Text } from "../../../shared/ds";
import type { BriefingKind, BriefingSummary } from "../../../shared/ipc";
import type { ExternalUrl } from "../../../shared/lib";
import { briefingText } from "../messages";
import type { BriefingActivity } from "../model/activity";
import type { BriefingRefetchPhase } from "../model/briefings";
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

export type KindRun = {
  readonly kind: BriefingKind;
  readonly run: BriefingRun;
};

const KindRow = (props: { readonly offered: KindRun }): ReactElement => (
  <Inline gap="space-2" align="center" justify="between" wrap="wrap">
    {[
      <Text key="kind" variant="body-sm">
        {briefingText(props.offered.kind, "ko")}
      </Text>,
      <RunControl key="run" run={props.offered.run} />,
    ]}
  </Inline>
);

export const Empty = (props: {
  readonly layout: BriefingLayout;
  readonly activity: BriefingActivity;
  readonly refetchPhase?: BriefingRefetchPhase | undefined;
  readonly runs?: readonly KindRun[];
}): ReactElement => {
  const offered = (props.runs ?? []).filter(
    ({ run }) => runVisibility(run) === "shown",
  );
  const phase: BriefingRefetchPhase =
    props.activity === "updating" || props.refetchPhase === "fetching"
      ? "fetching"
      : "idle";
  return (
    <Card
      title={briefingText("emptyTitle", "ko")}
      layout={props.layout}
      meta={props.activity === "updating" ? <Updating /> : undefined}
      activity={{
        phase,
        label: briefingText(
          props.activity === "updating" ? "updating" : "refreshing",
          "ko",
        ),
      }}
    >
      <Stack gap="space-3">
        {[
          <Text key="body" variant="body-sm" tone="ink-muted">
            {briefingText("emptyBody", "ko")}
          </Text>,
          ...offered.map((row): ReactElement => (
            <KindRow key={row.kind} offered={row} />
          )),
        ]}
      </Stack>
    </Card>
  );
};

const failedUpdateNotice = (
  failedUpdate: BriefingSummary,
  run: BriefingRun | undefined,
): ReactElement => {
  const reason =
    failedUpdate.outcome.kind === "failed"
      ? briefingText(failedUpdate.outcome.reason, "ko")
      : briefingText("failedTitle", "ko");
  const details = (
    <Stack gap="space-1">
      <Inline gap="space-2" align="center" wrap="wrap">
        <Badge tone="alert">{briefingText("updateFailed", "ko")}</Badge>
        <Text variant="caption" tone="ink-muted">
          {briefingText(failedUpdate.kind, "ko")}
        </Text>
      </Inline>
      <Text variant="caption" tone="ink-muted">
        {reason}
      </Text>
    </Stack>
  );
  if (runVisibility(run) !== "shown") {
    return details;
  }
  return (
    <Inline gap="space-2" justify="between" align="center" wrap="wrap">
      {details}
      <RunControl run={run} />
    </Inline>
  );
};

export const Summary = (props: {
  readonly latest: BriefingSummary;
  readonly failedUpdate?: BriefingSummary | undefined;
  readonly activity: BriefingActivity;
  readonly refetchPhase?: BriefingRefetchPhase | undefined;
  readonly layout: BriefingLayout;
  readonly openSource: (url: ExternalUrl) => void;
  readonly open: () => void;
  readonly run?: BriefingRun | undefined;
}): ReactElement => (
  <Card
    title={briefingText(props.latest.kind, "ko")}
    meta={<Stamp briefing={props.latest} activity={props.activity} />}
    activity={{
      phase:
        props.activity === "updating" || props.refetchPhase === "fetching"
          ? "fetching"
          : "idle",
      label: briefingText(
        props.activity === "updating" ? "updating" : "refreshing",
        "ko",
      ),
    }}
    layout={props.layout}
    actions={{
      label: briefingText("openBriefing", "ko"),
      onPress: props.open,
    }}
  >
    {props.failedUpdate === undefined ? (
      <WithRun run={props.run}>
        {props.latest.outcome.kind === "failed" ? (
          <Text>{briefingText(props.latest.outcome.reason, "ko")}</Text>
        ) : (
          <Body
            briefing={props.latest}
            onOpenSource={props.openSource}
            presentation="dashboard"
          />
        )}
      </WithRun>
    ) : (
      <Stack gap="space-3">
        {failedUpdateNotice(props.failedUpdate, props.run)}
        <Divider />
        <Body
          briefing={props.latest}
          onOpenSource={props.openSource}
          presentation="dashboard"
        />
      </Stack>
    )}
  </Card>
);
