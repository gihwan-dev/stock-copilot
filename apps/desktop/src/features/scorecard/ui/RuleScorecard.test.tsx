import { expect, test } from "vitest";
import { Stack } from "../../../shared/ds";
import type { RuleSignalExportSummaryView } from "../../../shared/ipc";
import {
  err,
  ok,
  parseChartDecimal,
  parseFreeText,
  parseTimestamp,
  type Result,
} from "../../../shared/lib";
import {
  feedbackOf,
  RuleExportStatus,
  type RuleExportFeedback,
} from "./RuleExportStatus";

const okValue = <T, E>(result: Result<T, E>): T =>
  result.kind === "ok" ? result.value : expect.unreachable();

const summary = (): RuleSignalExportSummaryView => ({
  exportedCount: okValue(parseChartDecimal("14")),
  savedPath: okValue(
    parseFreeText(
      "/Users/example/Library/Application Support/com.stockcopilot.desktop/exports/rule-signals/rule-signals-latest.json",
    ),
  ),
  exportedAt: okValue(parseTimestamp("2026-12-06T21:00:00+09:00")),
});

test("feedbackOf maps idle, pending, mutation error, ok, and err states deterministically", () => {
  const item = summary();
  expect(feedbackOf("idle", undefined)).toEqual({ status: "idle" });
  expect(feedbackOf("pending", undefined)).toEqual({ status: "pending" });
  expect(feedbackOf("pending", ok(item))).toEqual({ status: "pending" });
  expect(feedbackOf("failed", undefined)).toEqual({ status: "failed" });
  expect(feedbackOf("failed", ok(item))).toEqual({ status: "failed" });
  expect(feedbackOf("idle", ok(item))).toEqual({
    status: "done",
    summary: item,
  });
  expect(
    feedbackOf("idle", err({ kind: "command", error: { kind: "retryable" } })),
  ).toEqual({ status: "failed" });
});

test("RuleExportStatus keeps a persistent polite Stack container across every state", () => {
  const states: readonly RuleExportFeedback[] = [
    { status: "idle" },
    { status: "pending" },
    { status: "failed" },
    { status: "done", summary: summary() },
  ];
  states.forEach((feedback) => {
    const node = RuleExportStatus({ feedback });
    expect(node.type).toBe(Stack);
    expect(node.props).toMatchObject({
      gap: "space-1",
      live: "polite",
    });
  });
});
