import type { ReactElement } from "react";
import { Card, EmptyState, Page, Skeleton, Stack } from "../../../shared/ds";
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
  readonly layout?: BriefingLayout;
}): ReactElement => (
  <Card
    title={briefingText("errorTitle", "ko")}
    layout={props.layout ?? "flow"}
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
  runOf,
  openSource,
  openHistory,
  openInstrument,
}: {
  readonly latest: BriefingSummary;
  readonly activity: (scope: ActivityScope) => BriefingActivity;
  readonly runOf: (kind: BriefingKind) => BriefingRun;
  readonly past: readonly BriefingSummary[];
  readonly layout: BriefingLayout;
  readonly openSource: ReturnType<typeof useOpenSource>;
  readonly openHistory: () => void;
  readonly openInstrument: ((symbol: EntityId) => void) | undefined;
}): ReactElement => {
  return (
    <Stack gap="space-4">
      <BriefingView
        layout={layout}
        briefing={latest}
        activity={activity(latest.kind)}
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
          run={runOf(briefing.kind)}
          onOpenSource={openSource}
          onOpenHistory={undefined}
          onOpenInstrument={openInstrument}
        />
      ))}
    </Stack>
  );
};

const SummaryCard = (props: {
  readonly latest: BriefingSummary;
  readonly past: readonly BriefingSummary[];
  readonly activity: (scope: ActivityScope) => BriefingActivity;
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
      run={props.runOf(activeKind)}
      layout={props.layout}
      openSource={props.openSource}
      open={props.open}
    />
  );
};

export const BriefingCard = (props: {
  readonly load: Load;
  readonly jobs: JobRunClient;
  readonly presentation?: "summary" | "full";
  readonly onOpenHistory: () => void;
  readonly onOpenInstrument?: (symbol: EntityId) => void;
  readonly layout?: BriefingLayout;
}): ReactElement => {
  const briefings = useBriefings(props.load, "latest");
  const activity = useBriefingActivity(props.jobs.load);
  const runOf = useBriefingRuns(props.jobs);
  const emptyRuns = sessionKinds.map((kind): KindRun => ({
    kind,
    run: runOf(kind),
  }));
  const openSource = useOpenSource();
  const layout = props.layout ?? "flow";
  switch (briefings.view.status) {
    case "loading":
      return <Loading layout={layout} />;
    case "empty":
      return (
        <Empty layout={layout} activity={activity("any")} runs={emptyRuns} />
      );
    case "error":
      return <Failed retry={briefings.retry} layout={layout} />;
    case "ready": {
      const latest = briefings.view.data.latest;
      if (latest === undefined)
        return (
          <Empty layout={layout} activity={activity("any")} runs={emptyRuns} />
        );
      if (props.presentation === "summary")
        return (
          <SummaryCard
            latest={latest}
            past={briefings.view.data.past}
            activity={activity}
            runOf={runOf}
            layout={layout}
            openSource={openSource}
            open={props.onOpenHistory}
          />
        );
      return (
        <SessionCards
          latest={latest}
          past={briefings.view.data.past}
          layout={layout}
          activity={activity}
          runOf={runOf}
          openSource={openSource}
          openHistory={props.onOpenHistory}
          openInstrument={props.onOpenInstrument}
        />
      );
    }
  }
};

const HistoryBody = (props: {
  readonly load: Load;
  readonly onOpenInstrument: ((symbol: EntityId) => void) | undefined;
}): ReactElement => {
  const briefings = useBriefings(props.load, "past");
  const openSource = useOpenSource();
  switch (briefings.view.status) {
    case "loading":
      return <Loading />;
    case "empty":
      return (
        <EmptyState title={briefingText("historyEmptyTitle", "ko")}>
          {briefingText("historyEmptyBody", "ko")}
        </EmptyState>
      );
    case "error":
      return <Failed retry={briefings.retry} />;
    case "ready":
      return (
        <Stack gap="space-4">
          {briefings.view.data.past.map((briefing): ReactElement => (
            <BriefingView
              key={briefing.id}
              briefing={briefing}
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
  readonly onBack: () => void;
  readonly onOpenInstrument?: (symbol: EntityId) => void;
}): ReactElement => (
  <Page
    title={briefingText("historyTitle", "ko")}
    actions={{
      label: briefingText("backToHome", "ko"),
      onPress: props.onBack,
    }}
  >
    <HistoryBody load={props.load} onOpenInstrument={props.onOpenInstrument} />
  </Page>
);
