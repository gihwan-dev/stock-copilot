import type { ReactElement } from "react";
import { Card, Skeleton, Stack } from "../../../shared/ds";
import type {
  BriefingKind,
  BriefingSummary,
  JobRunClient,
  ScreenSources,
} from "../../../shared/ipc";
import type { EntityId } from "../../../shared/lib";
import { briefingText } from "../messages";
import type { ActivityScope, BriefingActivity } from "../model/activity";
import {
  selectSummaryBriefing,
  useBriefingActivity,
  useBriefings,
  useOpenSource,
  type BriefingRefetchPhase,
} from "../model/briefings";
import { useBriefingRuns, type BriefingRun } from "../model/runs";
import { Empty, Summary, type KindRun } from "./BriefingSummary";
import { BriefingView, type BriefingLayout } from "./BriefingView";

type Load = ScreenSources["briefings"];

const Loading = (props: { readonly layout?: BriefingLayout }): ReactElement => (
  <Card
    title={briefingText("loadingTitle", "ko")}
    layout={props.layout ?? "flow"}
  >
    <Skeleton variant="text" lines={3} />
  </Card>
);

const Failed = (props: {
  readonly retry: () => void;
  readonly refetchPhase: BriefingRefetchPhase;
  readonly layout?: BriefingLayout;
}): ReactElement => (
  <Card
    title={briefingText("errorTitle", "ko")}
    layout={props.layout ?? "flow"}
    activity={{
      phase: props.refetchPhase,
      label: briefingText("refreshing", "ko"),
    }}
    actions={{ label: briefingText("retry", "ko"), onPress: props.retry }}
  >
    <Stack gap="space-1">{[]}</Stack>
  </Card>
);

const sessionKinds = ["morning", "pre-us-market"] as const;

const otherSessions = (
  latest: BriefingSummary,
  past: readonly BriefingSummary[],
): readonly BriefingSummary[] => {
  return sessionKinds
    .filter((kind) => kind !== latest.kind)
    .map((kind) => past.find((briefing) => briefing.kind === kind))
    .filter((briefing) => briefing !== undefined);
};

const SessionCards = ({
  latest,
  past,
  layout,
  activity,
  refetchPhase,
  runOf,
  openSource,
  openHistory,
  openInstrument,
}: {
  readonly latest: BriefingSummary;
  readonly activity: (scope: ActivityScope) => BriefingActivity;
  readonly refetchPhase: BriefingRefetchPhase;
  readonly runOf: (kind: BriefingKind) => BriefingRun;
  readonly past: readonly BriefingSummary[];
  readonly layout: BriefingLayout;
  readonly openSource: ReturnType<typeof useOpenSource>;
  readonly openHistory: () => void;
  readonly openInstrument: ((symbol: EntityId) => void) | undefined;
}): ReactElement => (
  <Stack gap="space-4">
    <BriefingView
      layout={layout}
      briefing={latest}
      activity={activity(latest.kind)}
      refetchPhase={refetchPhase}
      run={runOf(latest.kind)}
      onOpenSource={openSource}
      onOpenHistory={past.length === 0 ? undefined : openHistory}
      onOpenInstrument={openInstrument}
    />
    {otherSessions(latest, past).map((briefing) => (
      <BriefingView
        key={briefing.id}
        briefing={briefing}
        activity={activity(briefing.kind)}
        refetchPhase={refetchPhase}
        run={runOf(briefing.kind)}
        onOpenSource={openSource}
        onOpenHistory={undefined}
        onOpenInstrument={openInstrument}
      />
    ))}
  </Stack>
);

const SummaryCard = (props: {
  readonly latest: BriefingSummary;
  readonly past: readonly BriefingSummary[];
  readonly activity: (scope: ActivityScope) => BriefingActivity;
  readonly refetchPhase: BriefingRefetchPhase;
  readonly runOf: (kind: BriefingKind) => BriefingRun;
  readonly layout: BriefingLayout;
  readonly openSource: ReturnType<typeof useOpenSource>;
  readonly open: () => void;
}): ReactElement => {
  const selected = selectSummaryBriefing(props.latest, props.past);
  const activeKind = (selected.failedUpdate ?? selected.display).kind;
  return (
    <Summary
      latest={selected.display}
      failedUpdate={selected.failedUpdate}
      activity={props.activity(activeKind)}
      refetchPhase={props.refetchPhase}
      run={props.runOf(activeKind)}
      layout={props.layout}
      openSource={props.openSource}
      open={props.open}
    />
  );
};

const ReadyBriefing = (props: {
  readonly latest: BriefingSummary;
  readonly past: readonly BriefingSummary[];
  readonly presentation: "summary" | "dock-summary" | "full" | undefined;
  readonly activity: (scope: ActivityScope) => BriefingActivity;
  readonly refetchPhase: BriefingRefetchPhase;
  readonly runOf: (kind: BriefingKind) => BriefingRun;
  readonly layout: BriefingLayout;
  readonly openSource: ReturnType<typeof useOpenSource>;
  readonly openHistory: () => void;
  readonly openInstrument: ((symbol: EntityId) => void) | undefined;
}): ReactElement =>
  props.presentation === "summary" || props.presentation === "dock-summary" ? (
    <SummaryCard
      latest={props.latest}
      past={props.past}
      activity={props.activity}
      refetchPhase={props.refetchPhase}
      runOf={props.runOf}
      layout={props.layout}
      openSource={props.openSource}
      open={props.openHistory}
    />
  ) : (
    <SessionCards
      latest={props.latest}
      past={props.past}
      layout={props.layout}
      activity={props.activity}
      refetchPhase={props.refetchPhase}
      runOf={props.runOf}
      openSource={props.openSource}
      openHistory={props.openHistory}
      openInstrument={props.openInstrument}
    />
  );

const idleActivity = (): BriefingActivity => "idle";

export const BriefingCard = (props: {
  readonly load: Load;
  readonly jobs: JobRunClient;
  readonly presentation?: "summary" | "dock-summary" | "full";
  readonly onOpenHistory: () => void;
  readonly onOpenInstrument?: (symbol: EntityId) => void;
  readonly layout?: BriefingLayout;
}): ReactElement => {
  const briefings = useBriefings(props.load, "latest");
  const trackedActivity = useBriefingActivity(props.jobs.load);
  const activity =
    props.presentation === "dock-summary" ? idleActivity : trackedActivity;
  const runOf = useBriefingRuns(props.jobs);
  const emptyRuns = sessionKinds.map((kind): KindRun => ({
    kind,
    run: runOf(kind),
  }));
  const openSource = useOpenSource();
  const layout = props.layout ?? "flow";
  const emptyCard = (
    <Empty
      layout={layout}
      activity={trackedActivity("any")}
      refetchPhase={briefings.phase}
      runs={emptyRuns}
    />
  );
  switch (briefings.view.status) {
    case "loading":
      return <Loading layout={layout} />;
    case "empty":
      return emptyCard;
    case "error":
      return (
        <Failed
          retry={briefings.retry}
          refetchPhase={briefings.phase}
          layout={layout}
        />
      );
    case "ready": {
      const latest = briefings.view.data.latest;
      if (latest === undefined) return emptyCard;
      return (
        <ReadyBriefing
          latest={latest}
          past={briefings.view.data.past}
          presentation={props.presentation}
          activity={activity}
          refetchPhase={briefings.phase}
          runOf={runOf}
          layout={layout}
          openSource={openSource}
          openHistory={props.onOpenHistory}
          openInstrument={props.onOpenInstrument}
        />
      );
    }
  }
};
