import { expect, test } from "vitest";
import { Text } from "../../../shared/ds";
import type { ResearchReasonView, ResearchSection } from "../../../shared/ipc";
import { researchText } from "../messages";
import { ResearchStatusLine, type ResearchTopic } from "./ResearchStatusLine";

const makeSection = (
  status: ResearchSection["status"],
  reason?: ResearchReasonView,
): ResearchSection => ({
  status,
  ...(reason === undefined ? {} : { reason }),
  asOf: null,
  entries: [],
  sources: [],
  notices: [],
});

test("ResearchStatusLine hides status copy when ready and uses muted tone for refreshing and empty reasons", () => {
  expect(
    ResearchStatusLine({ topic: "holdings", report: makeSection("ready") }),
  ).toBeNull();
  expect(
    ResearchStatusLine({
      topic: "economy",
      report: makeSection("refreshing"),
    }),
  ).toMatchObject({
    type: Text,
    props: { tone: "ink-muted", children: researchText.refreshing },
  });

  const emptyCases: readonly (readonly [
    ResearchTopic,
    ResearchReasonView | undefined,
    typeof researchText.empty,
  ])[] = [
    [
      "holdings",
      "noConnectorOrAccount",
      researchText.reasonNoConnectorOrAccount,
    ],
    ["holdings", "noHoldings", researchText.reasonNoHoldings],
    ["candidates", "noHoldings", researchText.reasonNoHoldingsCandidates],
    [
      "candidates",
      "noQualifiedCandidates",
      researchText.reasonNoQualifiedCandidates,
    ],
    ["economy", "notRunYet", researchText.reasonNotRunYet],
    ["candidates", undefined, researchText.empty],
  ];

  emptyCases.forEach(([topic, reason, expected]) => {
    expect(
      ResearchStatusLine({ topic, report: makeSection("empty", reason) }),
    ).toMatchObject({
      type: Text,
      props: { tone: "ink-muted", children: expected },
    });
  });
});

test("ResearchStatusLine uses alert tone and distinct copy for each failure reason", () => {
  const failureCases: readonly (readonly [
    ResearchTopic,
    ResearchReasonView | undefined,
    typeof researchText.failed,
  ])[] = [
    ["holdings", "accountSyncPending", researchText.reasonAccountSyncPending],
    ["holdings", "accountSyncFailed", researchText.reasonAccountSyncFailed],
    [
      "economy",
      "marketDataUnavailable",
      researchText.reasonMarketDataUnavailable,
    ],
    ["candidates", "aiUnavailable", researchText.reasonAiUnavailable],
    ["candidates", "timedOut", researchText.reasonTimedOut],
    ["holdings", "storageUnavailable", researchText.reasonStorageUnavailable],
    ["holdings", undefined, researchText.failed],
  ];

  failureCases.forEach(([topic, reason, expected]) => {
    expect(
      ResearchStatusLine({ topic, report: makeSection("failed", reason) }),
    ).toMatchObject({
      type: Text,
      props: { tone: "alert", children: expected },
    });
  });
});
