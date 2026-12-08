import { act } from "react";
import { expect, test, vi } from "vitest";
import { builtinEnvironments } from "vitest/runtime";
import {
  Badge,
  Card,
  DataText,
  Stack,
  StatusBar,
  Table,
  Text,
} from "../../../shared/ds";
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
): T => (parsed.kind === "ok" ? parsed.value : expect.unreachable());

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
  readonly summaryKey: StatusMessageKey;
  readonly barTone: "error" | "warning" | "none";
};

const assertCard = (entry: ReconciliationCase): void => {
  const view = sampleView(
    entry.status,
    entry.status === "mismatched" ? "with-issue" : "no-issue",
  );
  const card = OrderReconciliationCard({ reconciliation: view });
  expect(card.type).toBe(Card);
  expect(card.props).toHaveProperty(
    "title",
    statusText("reconciliationTitle", "ko"),
  );
  expect(card.props).not.toHaveProperty("actions");
  expect(card.props).toHaveProperty("children.type", Stack);
  const badgePath = "children.props.children.0.props.children.0";
  expect(card.props).toHaveProperty(`${badgePath}.type`, Badge);
  expect(card.props).toHaveProperty(`${badgePath}.props.tone`, entry.tone);
  expect(card.props).toHaveProperty(
    `${badgePath}.props.children`,
    statusText(entry.badgeKey, "ko"),
  );
  const summaryPath = "children.props.children.1";
  expect(card.props).toHaveProperty(
    `${summaryPath}.type`,
    entry.barTone === "none" ? Text : StatusBar,
  );
  expect(card.props).toHaveProperty(
    `${summaryPath}.props.children`,
    statusText(entry.summaryKey, "ko"),
  );
  if (entry.barTone !== "none") {
    expect(card.props).toHaveProperty(
      `${summaryPath}.props.tone`,
      entry.barTone,
    );
    expect(card.props).not.toHaveProperty(`${summaryPath}.props.action`);
  }
  const issuesPath = "children.props.children.2";
  if (entry.status === "mismatched") {
    expect(card.props).toHaveProperty(`${issuesPath}.type`, Table.Root);
    expect(card.props).toHaveProperty(
      `${issuesPath}.props.caption`,
      statusText("reconciliationIssuesCaption", "ko"),
    );
    const cellPath = `${issuesPath}.props.children.1.props.children.0.props.children.0.props.children`;
    expect(card.props).toHaveProperty(`${cellPath}.type`, DataText);
    expect(card.props).toHaveProperty(
      `${cellPath}.props.value`,
      view.issues[0]?.orderId,
    );
  } else {
    expect(card.props).toHaveProperty(issuesPath, []);
  }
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
  expect(card.props).not.toHaveProperty("actions");
});

test.each<ReconciliationCase>([
  {
    status: "consistent",
    tone: "primary",
    badgeKey: "reconciliationBadgeConsistent",
    summaryKey: "reconciliationConsistent",
    barTone: "none",
  },
  {
    status: "mismatched",
    tone: "alert",
    badgeKey: "reconciliationBadgeMismatched",
    summaryKey: "reconciliationMismatched",
    barTone: "error",
  },
  {
    status: "incomplete",
    tone: "neutral",
    badgeKey: "reconciliationBadgeIncomplete",
    summaryKey: "reconciliationIncomplete",
    barTone: "none",
  },
  {
    status: "failed",
    tone: "alert",
    badgeKey: "reconciliationBadgeFailed",
    summaryKey: "reconciliationFailed",
    barTone: "warning",
  },
])(
  "renders $status reconciliation state with expected badge and omits ghost issue stack when empty",
  (entry) => {
    assertCard(entry);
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
  assertCard({
    status: "mismatched",
    tone: "alert",
    badgeKey: "reconciliationBadgeMismatched",
    summaryKey: "reconciliationMismatched",
    barTone: "error",
  });
  assertCard({
    status: "failed",
    tone: "alert",
    badgeKey: "reconciliationBadgeFailed",
    summaryKey: "reconciliationFailed",
    barTone: "warning",
  });
});
