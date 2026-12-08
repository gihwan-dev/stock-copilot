import { expect, test } from "vitest";
import { Badge, Card, Stack, Table, Text } from "../../../shared/ds";
import type {
  OrderReconciliationStatus,
  OrderReconciliationView,
} from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  parseTimestamp,
  text,
} from "../../../shared/lib";
import { statusText, type StatusMessageKey } from "../messages";
import { OrderReconciliationCard } from "./StatusTables";

const must = <T,>(
  parsed: { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" },
): T => {
  if (parsed.kind !== "ok") return expect.unreachable();
  return parsed.value;
};

const sampleView = (
  status: OrderReconciliationStatus,
  withIssue: "with-issue" | "no-issue",
): OrderReconciliationView => ({
  status,
  checkedAt: must(parseTimestamp("2026-11-25T10:15:00+09:00")),
  issues:
    withIssue === "with-issue"
      ? [
          {
            id: must(parseEntityId("accepted-but-missing:cli-1")),
            kind: "accepted-but-missing",
            orderId: must(parseFreeText("ord-999")),
            detail: must(parseFreeText(text("app.readySummary", "ko"))),
          },
        ]
      : [],
});

type ReconciliationCase = {
  readonly status: OrderReconciliationStatus;
  readonly tone: "neutral" | "primary" | "alert";
  readonly badgeKey: StatusMessageKey;
  readonly summaryKey: StatusMessageKey;
};

test("shows empty table when no reconciliation has run yet", () => {
  const card = OrderReconciliationCard({ reconciliation: undefined });
  expect(card).toMatchObject({
    type: Card,
    props: {
      title: statusText("reconciliationTitle", "ko"),
      children: {
        type: Table.Root,
        props: { empty: statusText("reconciliationEmpty", "ko") },
      },
    },
  });
});

test.each<ReconciliationCase>([
  {
    status: "consistent",
    tone: "primary",
    badgeKey: "reconciliationBadgeConsistent",
    summaryKey: "reconciliationConsistent",
  },
  {
    status: "mismatched",
    tone: "alert",
    badgeKey: "reconciliationBadgeMismatched",
    summaryKey: "reconciliationMismatched",
  },
  {
    status: "incomplete",
    tone: "neutral",
    badgeKey: "reconciliationBadgeIncomplete",
    summaryKey: "reconciliationIncomplete",
  },
  {
    status: "failed",
    tone: "alert",
    badgeKey: "reconciliationBadgeFailed",
    summaryKey: "reconciliationFailed",
  },
])(
  "renders $status reconciliation state with expected badge and plain summary",
  (entry) => {
    const view = sampleView(
      entry.status,
      entry.status === "mismatched" ? "with-issue" : "no-issue",
    );
    const card = OrderReconciliationCard({ reconciliation: view });
    expect(card).toMatchObject({
      type: Card,
      props: {
        title: statusText("reconciliationTitle", "ko"),
        children: {
          type: Stack,
          props: {
            children: [
              {
                props: {
                  children: [
                    {
                      type: Badge,
                      props: {
                        tone: entry.tone,
                        children: statusText(entry.badgeKey, "ko"),
                      },
                    },
                    expect.anything(),
                    expect.anything(),
                  ],
                },
              },
              {
                type: Text,
                props: { children: statusText(entry.summaryKey, "ko") },
              },
              expect.anything(),
            ],
          },
        },
      },
    });
  },
);
