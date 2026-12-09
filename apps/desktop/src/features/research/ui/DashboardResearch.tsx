import { useMutation, useQuery } from "@tanstack/react-query";
import { useCallback, useState, type ReactElement } from "react";
import { Card, DataText, Inline, Stack, Text } from "../../../shared/ds";
import {
  getDashboardResearch,
  openExternal,
  retryRefetchPhase,
  retryableRefetchMs,
  type ResearchEntryView,
  type ResearchSection,
  type ResearchSource,
} from "../../../shared/ipc";
import {
  queryKeys,
  type EntityId,
  type ExternalUrl,
} from "../../../shared/lib";
import { focusResearchSection } from "../../../shared/platform";
import { ComparisonPanel, type MarketFilter } from "./ComparisonGridPanel";
import { ResearchInstrumentAction } from "./DeterministicPanels";
import { LayerCards } from "./LayerCards";
import { ReportBody } from "./ReportBody";
import { researchCardActivity, researchCardMeta } from "./ResearchCardHeader";
import {
  ResearchStatusLine,
  researchNoticeMessage,
  type ResearchTopic,
} from "./ResearchStatusLine";
import { Sources, type ListState } from "./Sources";
import { researchText } from "../messages";

const topics = ["holdings", "candidates", "economy"] as const;
type Topic = ResearchTopic;

const ReportEntryRow = (props: {
  readonly entry: ResearchEntryView;
  readonly topic: Topic;
  readonly citations: readonly ResearchSource[];
  readonly open: (symbol: EntityId) => void;
  readonly reveal: (number: EntityId) => void;
  readonly onOpenLink: (url: ExternalUrl) => void;
}): ReactElement => (
  <Stack
    gap="space-1"
    context={{
      label: props.entry.displayName ?? researchText[props.topic],
      scopeKind: "item",
    }}
  >
    {props.entry.symbol === null ? (
      []
    ) : (
      <Inline gap="space-2" align="center" wrap="wrap">
        {props.entry.displayName === null ? (
          []
        ) : (
          <DataText value={props.entry.displayName} variant="emphasis" />
        )}
        <DataText value={props.entry.symbol} variant="code" />
        {props.topic === "candidates" && props.entry.detail === "available" ? (
          <ResearchInstrumentAction
            symbol={props.entry.symbol}
            open={props.open}
          />
        ) : (
          []
        )}
      </Inline>
    )}
    <ReportBody
      body={props.entry.body}
      citations={props.citations}
      onLocalCitation={props.reveal}
      onOpenLink={props.onOpenLink}
    />
  </Stack>
);

type ReportProps = {
  readonly topic: Topic;
  readonly open: (symbol: EntityId) => void;
  readonly report: ResearchSection;
};

const Report = ({ report, topic, open }: ReportProps): ReactElement => {
  const link = useMutation({ mutationFn: openExternal });
  const [sourceList, setSourceList] = useState<ListState>("closed");
  const [selectedMarket, setSelectedMarket] = useState<MarketFilter>("all");
  const reveal = useCallback(
    (number: EntityId): void => {
      focusResearchSection(topic, number, () => {
        setSourceList("open");
      });
    },
    [topic],
  );
  const layers = report.layerCards ?? [];
  const rows = report.comparisonRows ?? [];
  const hasCandidateTable = topic === "candidates" && rows.length > 0;
  return (
    <Stack gap="space-2">
      <ResearchStatusLine report={report} />
      {report.notices.map((notice) => (
        <Text key={notice} tone="ink-muted">
          {researchNoticeMessage(topic, report, notice)}
        </Text>
      ))}
      {layers.length === 0 ? [] : <LayerCards cards={layers} />}
      {hasCandidateTable ? (
        <ComparisonPanel
          rows={rows}
          selectedMarket={selectedMarket}
          onSelectMarket={setSelectedMarket}
          open={open}
          entries={report.entries}
          citations={report.sources}
          reveal={reveal}
          onOpenLink={link.mutate}
        />
      ) : (
        report.entries.map((entry) => (
          <ReportEntryRow
            key={entry.symbol ?? entry.body}
            entry={entry}
            topic={topic}
            citations={report.sources}
            open={open}
            reveal={reveal}
            onOpenLink={link.mutate}
          />
        ))
      )}
      <Sources
        report={report}
        topic={topic}
        state={sourceList}
        change={setSourceList}
      />
    </Stack>
  );
};

const hasDeferredRows = (section: ResearchSection): "yes" | "no" =>
  (section.comparisonRows ?? []).some((row) => row.data === "deferred")
    ? "yes"
    : "no";

const researchRefetchMs = (
  result: Awaited<ReturnType<typeof getDashboardResearch>> | undefined,
): 5000 | 60_000 | 300_000 | ReturnType<typeof retryableRefetchMs> => {
  if (result?.kind === "err") {
    const retry = retryableRefetchMs(result);
    return retry === 0 ? 300_000 : retry;
  }
  if (result?.kind !== "ok") return 300_000;
  if (topics.some((topic) => result.value[topic].status === "refreshing"))
    return 5000;
  return hasDeferredRows(result.value.candidates) === "yes" ? 60_000 : 300_000;
};

const ResearchCardView = (props: {
  readonly topic: Topic;
  readonly section: ResearchSection | undefined;
  readonly pending: "yes" | "no";
  readonly refetching: "yes" | "no";
  readonly open: (symbol: EntityId) => void;
}): ReactElement => (
  <Card
    title={researchText[props.topic]}
    meta={researchCardMeta(
      props.section?.asOf ?? null,
      props.section?.progress,
    )}
    activity={researchCardActivity(props.section, props.refetching)}
  >
    {props.section === undefined ? (
      <Text tone={props.pending === "yes" ? "ink-muted" : "alert"}>
        {props.pending === "yes"
          ? researchText.loading
          : researchText.loadFailed}
      </Text>
    ) : (
      <Report topic={props.topic} open={props.open} report={props.section} />
    )}
  </Card>
);

export const useDashboardResearch = (
  open: (symbol: EntityId) => void,
): ((topic: Topic) => ReactElement) => {
  const query = useQuery({
    queryKey: queryKeys.dashboardResearch,
    queryFn: getDashboardResearch,
    refetchInterval: (current) => researchRefetchMs(current.state.data),
  });
  const result = query.data;
  const refetching: "yes" | "no" =
    retryRefetchPhase(query.fetchStatus, result) === "fetching" ? "yes" : "no";
  const pending: "yes" | "no" = query.isPending ? "yes" : "no";
  return (topic): ReactElement => (
    <ResearchCardView
      topic={topic}
      section={result?.kind === "ok" ? result.value[topic] : undefined}
      pending={pending}
      refetching={refetching}
      open={open}
    />
  );
};
