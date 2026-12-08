import { act } from "react";
import { expect, test, vi } from "vitest";
import { builtinEnvironments } from "vitest/runtime";
import { Badge, Card, Stack, Table } from "../../../shared/ds";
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
import { mountApp } from "../../../shared/platform";
import { statusText, type StatusMessageKey } from "../messages";
import { OrderReconciliationCard } from "./StatusTables";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;

const must = <T,>(
  parsed: { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" },
): T => {
  if (parsed.kind !== "ok") return expect.unreachable();
  return parsed.value;
};

const setupHost = async (onFinished: OnFinished): Promise<void> => {
  const sandbox = {};
  const environment = await builtinEnvironments.jsdom.setup(sandbox, {
    jsdom: {
      html: '<!doctype html><html><body><div id="root"></div></body></html>',
    },
  });
  expect.assert("document" in sandbox);
  expect.assert("Node" in sandbox);
  const stubbed = vi
    .stubGlobal("window", sandbox)
    .stubGlobal("document", sandbox.document)
    .stubGlobal("Node", sandbox.Node)
    .stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  expect(stubbed).toBeDefined();
  onFinished(() => environment.teardown(sandbox));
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
};

test("shows empty placeholder when no reconciliation has run yet", () => {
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
  },
  {
    status: "mismatched",
    tone: "alert",
    badgeKey: "reconciliationBadgeMismatched",
  },
  {
    status: "incomplete",
    tone: "neutral",
    badgeKey: "reconciliationBadgeIncomplete",
  },
  {
    status: "failed",
    tone: "alert",
    badgeKey: "reconciliationBadgeFailed",
  },
])(
  "renders $status reconciliation state with expected badge and omits ghost issue stack when empty",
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
              { props: { status: entry.status } },
              entry.status === "mismatched"
                ? { props: { issues: view.issues } }
                : [],
            ],
          },
        },
      },
    });
  },
);

test("mounts all reconciliation states into DOM cleanly", async ({
  onTestFinished,
}) => {
  await setupHost(onTestFinished);
  const cases: readonly (OrderReconciliationView | undefined)[] = [
    undefined,
    sampleView("consistent", "no-issue"),
    sampleView("mismatched", "with-issue"),
    sampleView("incomplete", "no-issue"),
    sampleView("failed", "no-issue"),
  ];
  act(() => {
    mountApp(
      <Stack gap="space-2">
        {cases.map((reconciliation) => (
          <OrderReconciliationCard
            key={reconciliation?.status ?? "empty"}
            reconciliation={reconciliation}
          />
        ))}
      </Stack>,
    );
  });
  expect(cases).toHaveLength(5);
});
