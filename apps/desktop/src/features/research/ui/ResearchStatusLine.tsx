import type { ReactElement } from "react";
import { Badge, Text } from "../../../shared/ds";
import type {
  ResearchNoticeView,
  ResearchReasonView,
  ResearchSection,
} from "../../../shared/ipc";
import type { UiText } from "../../../shared/lib";
import { researchText } from "../messages";

export type ResearchTopic = "holdings" | "candidates" | "economy";

const reasonLabels = {
  noConnectorOrAccount: researchText.reasonNoConnectorOrAccount,
  noHoldings: researchText.reasonNoHoldings,
  noQualifiedCandidates: researchText.reasonNoQualifiedCandidates,
  notRunYet: researchText.reasonNotRunYet,
  accountSyncPending: researchText.reasonAccountSyncPending,
  accountSyncFailed: researchText.reasonAccountSyncFailed,
  marketDataUnavailable: researchText.reasonMarketDataUnavailable,
  aiUnavailable: researchText.reasonAiUnavailable,
  timedOut: researchText.reasonTimedOut,
  storageUnavailable: researchText.reasonStorageUnavailable,
} as const satisfies Record<ResearchReasonView, UiText>;

const noticeLabels = {
  krWarningsUnread: researchText.krWarningsUnread,
  usWarningsUnread: researchText.usWarningsUnread,
  aiSummaryWithheld: researchText.aiSummaryWithheld,
  partialAccountSync: researchText.partialAccountSync,
  aiSummaryUnavailable: researchText.aiSummaryUnavailable,
} as const satisfies Record<ResearchNoticeView, UiText>;

export const researchNoticeMessage = (
  topic: ResearchTopic,
  report: ResearchSection,
  notice: ResearchNoticeView,
): UiText => {
  if (
    notice === "aiSummaryUnavailable" &&
    topic === "candidates" &&
    (report.comparisonRows?.length ?? 0) > 0
  ) {
    return researchText.aiSummaryUnavailableComparison;
  }
  return noticeLabels[notice];
};

const statusMessage = (report: ResearchSection): UiText | undefined => {
  if (report.status === "ready") return undefined;
  if (report.status === "refreshing") return researchText.refreshing;
  if (report.reason !== undefined) return reasonLabels[report.reason];
  return researchText[report.status];
};

const hasPreservedContent = (report: ResearchSection): "yes" | "no" =>
  report.entries.length > 0 ||
  (report.comparisonRows?.length ?? 0) > 0 ||
  (report.layerCards?.length ?? 0) > 0
    ? "yes"
    : "no";

export const ResearchStatusLine = (props: {
  readonly report: ResearchSection;
}): ReactElement | null => {
  if (
    props.report.status === "refreshing" &&
    hasPreservedContent(props.report) === "yes"
  ) {
    return <Badge tone="neutral">{researchText.refreshingBadge}</Badge>;
  }
  const copy = statusMessage(props.report);
  if (copy === undefined) return null;
  return (
    <Text tone={props.report.status === "failed" ? "alert" : "ink-muted"}>
      {copy}
    </Text>
  );
};
