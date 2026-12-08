import { expect, test } from "vitest";
import { text } from "../lib";
import { statusIpcText } from "./messages";
import { wire } from "./schema";
import { settleStatus } from "./status-schema";
import { responses } from "./testing/responses";

const sampleParseDrops = [
  {
    source: "dart-fundamentals",
    stage: "dart-fundamentals",
    reason: "unmapped-account-label",
    dropped_count: 3,
    last_seen_at: "2026-12-09T09:15:00+09:00",
    detail: "dart-missing-core-accounts",
  },
  {
    source: "toss-broker",
    stage: "market-candles",
    reason: "invalid-row-timestamp",
    dropped_count: 2,
    last_seen_at: "2026-12-09T09:10:00+09:00",
    detail: "history-skipped future=2",
  },
  {
    source: "ai-analysis",
    stage: "ai-output-verification",
    reason: "claim-verification-rejected",
    dropped_count: 1,
    last_seen_at: "2026-12-09T09:05:00+09:00",
    detail: "dashboard-research-audit-withheld",
  },
] as const;

test("settleStatus defaults parseDrops to empty when omitted", () => {
  const empty = settleStatus({
    status: "ok",
    data: wire(responses.getStatus),
  });
  expect(empty.kind).toBe("ok");
  if (empty.kind !== "ok") return;
  expect(empty.value.parseDrops).toStrictEqual([]);
  expect(empty.value.parseDropsTotal).toBeUndefined();
});

test("settleStatus maps populated parse drop rows to localized labels", () => {
  const populated = settleStatus({
    status: "ok",
    data: wire({
      ai_runtime: "ready",
      ai_resumes_at: null,
      sources: [],
      parse_drops: sampleParseDrops,
    }),
  });
  expect(populated.kind).toBe("ok");
  if (populated.kind !== "ok") return;
  expect.assert(populated.value.parseDrops !== undefined);
  expect(populated.value.parseDropsTotal).toBe("6");
  expect(
    populated.value.parseDrops.map((row) => [
      row.id,
      row.source,
      row.stage,
      row.reason,
      row.detail,
      row.droppedCount,
      row.lastSeenAt,
    ]),
  ).toStrictEqual([
    [
      "dart-fundamentals:dart-fundamentals:unmapped-account-label",
      text("source.dart-fundamentals", "ko"),
      statusIpcText("parseDropStage.dart-fundamentals", "ko"),
      statusIpcText("parseDropReason.unmapped-account-label", "ko"),
      statusIpcText("parseDropDetail.dart-missing-core-accounts", "ko"),
      "3",
      "2026-12-09T09:15:00+09:00",
    ],
    [
      "toss-broker:market-candles:invalid-row-timestamp",
      statusIpcText("parseDropSource.toss-broker", "ko"),
      statusIpcText("parseDropStage.market-candles", "ko"),
      statusIpcText("parseDropReason.invalid-row-timestamp", "ko"),
      statusIpcText("parseDropDetail.history-skipped", "ko"),
      "2",
      "2026-12-09T09:10:00+09:00",
    ],
    [
      "ai-analysis:ai-output-verification:claim-verification-rejected",
      statusIpcText("parseDropSource.ai-analysis", "ko"),
      statusIpcText("parseDropStage.ai-output-verification", "ko"),
      statusIpcText("parseDropReason.claim-verification-rejected", "ko"),
      statusIpcText("parseDropDetail.dashboard-research-audit-withheld", "ko"),
      "1",
      "2026-12-09T09:05:00+09:00",
    ],
  ]);
});

test("settleStatus rejects unknown parse drop stage, reason, or negative counts", () => {
  const badRows = [
    { ...sampleParseDrops[0], stage: "unknown-stage" },
    { ...sampleParseDrops[0], reason: "unknown-reason" },
    { ...sampleParseDrops[0], dropped_count: -1 },
  ];
  const outcomes = badRows.map(
    (row) =>
      settleStatus({
        status: "ok",
        data: wire({ ...responses.getStatus, parse_drops: [row] }),
      }).kind,
  );
  expect(outcomes).toStrictEqual(["err", "err", "err"]);
});
