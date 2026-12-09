import { expect, test } from "vitest";
import { Stack, Text } from "../../../shared/ds";
import type { RuleSignalExportSummaryView } from "../../../shared/ipc";
import {
  err,
  ok,
  parseChartDecimal,
  parseFreeText,
  parseTimestamp,
  type Result,
} from "../../../shared/lib";
import { scorecardText } from "../messages";
import { feedbackOf, RuleExportStatus } from "./RuleExportStatus";

const okValue = <T, E>(result: Result<T, E>): T =>
  result.kind === "ok" ? result.value : expect.unreachable();

const summary = (): RuleSignalExportSummaryView => ({
  exportedCount: okValue(parseChartDecimal("14")),
  savedPath: okValue(
    parseFreeText("/tmp/exports/rule-signals/rule-signals-latest.json"),
  ),
  exportedAt: okValue(parseTimestamp("2026-12-06T21:00:00+09:00")),
});

test("feedbackOf maps idle, pending, ok, and err states deterministically", () => {
  const item = summary();
  expect(feedbackOf("idle", undefined)).toEqual({ status: "idle" });
  expect(feedbackOf("pending", undefined)).toEqual({ status: "pending" });
  expect(feedbackOf("idle", ok(item))).toEqual({
    status: "done",
    summary: item,
  });
  expect(
    feedbackOf("idle", err({ kind: "command", error: { kind: "retryable" } })),
  ).toEqual({ status: "failed" });
});

test("RuleExportStatus renders polite status elements for every state", () => {
  const idle = RuleExportStatus({ feedback: { status: "idle" } });
  expect(idle.type).toBe(Text);
  expect(idle.props).toMatchObject({
    live: "polite",
    children: scorecardText("scorecard.ruleExportHint", "ko"),
  });

  const pending = RuleExportStatus({ feedback: { status: "pending" } });
  expect(pending.type).toBe(Text);
  expect(pending.props).toMatchObject({
    live: "polite",
    children: scorecardText("scorecard.ruleExporting", "ko"),
  });

  const failed = RuleExportStatus({ feedback: { status: "failed" } });
  expect(failed.type).toBe(Text);
  expect(failed.props).toMatchObject({
    tone: "alert",
    live: "polite",
    children: scorecardText("scorecard.ruleExportFailed", "ko"),
  });

  const done = RuleExportStatus({
    feedback: { status: "done", summary: summary() },
  });
  expect(done.type).toBe(Stack);
});
