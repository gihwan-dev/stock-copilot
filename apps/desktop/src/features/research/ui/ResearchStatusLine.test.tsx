import { expect, test } from "vitest";
import { Text } from "../../../shared/ds";
import type {
  QuantComparisonRowView,
  ResearchReasonView,
  ResearchSection,
} from "../../../shared/ipc";
import { parseEntityId, parseFreeText } from "../../../shared/lib";
import { researchText } from "../messages";
import {
  ResearchStatusLine,
  researchNoticeMessage,
  type ResearchTopic,
} from "./ResearchStatusLine";

const makeSection = (
  status: ResearchSection["status"],
  reason?: ResearchReasonView,
  comparisonRows?: readonly QuantComparisonRowView[],
): ResearchSection => ({
  status,
  ...(reason === undefined ? {} : { reason }),
  asOf: null,
  entries: [],
  sources: [],
  notices: [],
  ...(comparisonRows === undefined ? {} : { comparisonRows }),
});

const sampleCandidateRows = (): readonly QuantComparisonRowView[] => {
  const symbol = parseEntityId("000660");
  const displayName = parseFreeText("SK hynix");
  if (symbol.kind !== "ok" || displayName.kind !== "ok") return [];
  return [
    {
      symbol: symbol.value,
      displayName: displayName.value,
      market: "kr",
      role: "candidate",
      detail: "available",
      data: "keyMissing",
      scores: null,
    },
  ];
};

test("ResearchStatusLine hides status copy when ready and uses muted tone for refreshing and empty reasons", () => {
  expect(ResearchStatusLine({ report: makeSection("ready") })).toBeNull();
  expect(
    ResearchStatusLine({
      report: makeSection("refreshing"),
    }),
  ).toMatchObject({
    type: Text,
    props: { tone: "ink-muted", children: researchText.refreshing },
  });

  const emptyCases: readonly (readonly [
    ResearchReasonView | undefined,
    typeof researchText.empty,
  ])[] = [
    ["noConnectorOrAccount", researchText.reasonNoConnectorOrAccount],
    ["noHoldings", researchText.reasonNoHoldings],
    ["noQualifiedCandidates", researchText.reasonNoQualifiedCandidates],
    ["notRunYet", researchText.reasonNotRunYet],
    [undefined, researchText.empty],
  ];

  emptyCases.forEach(([reason, expected]) => {
    expect(
      ResearchStatusLine({ report: makeSection("empty", reason) }),
    ).toMatchObject({
      type: Text,
      props: { tone: "ink-muted", children: expected },
    });
  });
});

test("ResearchStatusLine uses alert tone and distinct copy for each failure reason", () => {
  const failureCases: readonly (readonly [
    ResearchReasonView | undefined,
    typeof researchText.failed,
  ])[] = [
    ["accountSyncPending", researchText.reasonAccountSyncPending],
    ["accountSyncFailed", researchText.reasonAccountSyncFailed],
    ["marketDataUnavailable", researchText.reasonMarketDataUnavailable],
    ["aiUnavailable", researchText.reasonAiUnavailable],
    ["timedOut", researchText.reasonTimedOut],
    ["storageUnavailable", researchText.reasonStorageUnavailable],
    [undefined, researchText.failed],
  ];

  failureCases.forEach(([reason, expected]) => {
    expect(
      ResearchStatusLine({ report: makeSection("failed", reason) }),
    ).toMatchObject({
      type: Text,
      props: { tone: "alert", children: expected },
    });
  });
});

test("researchNoticeMessage mentions comparison rows only for candidates with comparison rows", () => {
  const rows = sampleCandidateRows();
  expect(rows).toHaveLength(1);
  const withRows = makeSection("ready", undefined, rows);
  const withoutRows = makeSection("ready");
  expect(
    researchNoticeMessage("candidates", withRows, "aiSummaryUnavailable"),
  ).toBe(researchText.aiSummaryUnavailableComparison);
  const nonComparisonTopics: readonly ResearchTopic[] = [
    "holdings",
    "economy",
    "candidates",
  ];
  nonComparisonTopics.forEach((topic) => {
    expect(
      researchNoticeMessage(topic, withoutRows, "aiSummaryUnavailable"),
    ).toBe(researchText.aiSummaryUnavailable);
  });
  expect(
    researchNoticeMessage("holdings", withRows, "aiSummaryUnavailable"),
  ).toBe(researchText.aiSummaryUnavailable);
});
