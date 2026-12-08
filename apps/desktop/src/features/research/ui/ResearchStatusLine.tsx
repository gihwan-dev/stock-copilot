import type { ReactElement } from "react";
import { Text } from "../../../shared/ds";
import type { ResearchReasonView, ResearchSection } from "../../../shared/ipc";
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

const reasonMessage = (
  topic: ResearchTopic,
  reason: ResearchReasonView,
): UiText =>
  topic === "candidates" && reason === "noHoldings"
    ? researchText.reasonNoHoldingsCandidates
    : reasonLabels[reason];

const statusMessage = (
  topic: ResearchTopic,
  report: ResearchSection,
): UiText | undefined => {
  if (report.status === "ready") return undefined;
  if (report.status === "refreshing") return researchText.refreshing;
  if (report.reason !== undefined) return reasonMessage(topic, report.reason);
  return researchText[report.status];
};

export const ResearchStatusLine = (props: {
  readonly topic: ResearchTopic;
  readonly report: ResearchSection;
}): ReactElement | null => {
  const copy = statusMessage(props.topic, props.report);
  if (copy === undefined) return null;
  return (
    <Text tone={props.report.status === "failed" ? "alert" : "ink-muted"}>
      {copy}
    </Text>
  );
};
