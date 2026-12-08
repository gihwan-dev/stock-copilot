import { expect, test } from "vitest";
import {
  Card,
  ChartNumber,
  DataText,
  Table,
  TimestampText,
} from "../../../shared/ds";
import type { ParseDropRow } from "../../../shared/ipc";
import {
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
  parseTimestamp,
  text,
} from "../../../shared/lib";
import { statusText } from "../messages";
import { ParseDropsCard } from "./StatusTables";

const makeDrop = (): ParseDropRow => {
  const id = parseEntityId(
    "dart-fundamentals:dart-fundamentals:unmapped-account-label",
  );
  const source = parseFreeText(text("source.dart-fundamentals", "ko"));
  const stage = parseFreeText(statusText("parseDropStage", "ko"));
  const reason = parseFreeText(statusText("parseDropReason", "ko"));
  const detail = parseFreeText(statusText("parseDropDetail", "ko"));
  const droppedCount = parseChartDecimal("4");
  const lastSeenAt = parseTimestamp("2026-12-09T09:15:00+09:00");
  if (
    id.kind === "err" ||
    source.kind === "err" ||
    stage.kind === "err" ||
    reason.kind === "err" ||
    detail.kind === "err" ||
    droppedCount.kind === "err" ||
    lastSeenAt.kind === "err"
  ) {
    return expect.unreachable();
  }
  return {
    id: id.value,
    source: source.value,
    stage: stage.value,
    reason: reason.value,
    detail: detail.value,
    droppedCount: droppedCount.value,
    lastSeenAt: lastSeenAt.value,
  };
};

type ExpectedCell = {
  readonly type: typeof Table.RowHeader | typeof Table.Cell;
  readonly props: {
    readonly align?: "end";
    readonly wrap?: "wrap" | "nowrap";
    readonly children:
      | {
          readonly type: typeof DataText;
          readonly props: {
            readonly value: ParseDropRow["source"] | ParseDropRow["detail"];
          };
        }
      | {
          readonly type: typeof ChartNumber;
          readonly props: { readonly value: ParseDropRow["droppedCount"] };
        }
      | {
          readonly type: typeof TimestampText;
          readonly props: {
            readonly value: ParseDropRow["lastSeenAt"];
            readonly freshness: "record";
          };
        };
  };
};

const expectedDropRow = (
  drop: ParseDropRow,
): {
  readonly type: typeof Table.Row;
  readonly props: { readonly children: readonly ExpectedCell[] };
} => ({
  type: Table.Row,
  props: {
    children: [
      {
        type: Table.RowHeader,
        props: {
          wrap: "wrap",
          children: { type: DataText, props: { value: drop.source } },
        },
      },
      {
        type: Table.Cell,
        props: {
          wrap: "wrap",
          children: { type: DataText, props: { value: drop.stage } },
        },
      },
      {
        type: Table.Cell,
        props: {
          wrap: "wrap",
          children: { type: DataText, props: { value: drop.reason } },
        },
      },
      {
        type: Table.Cell,
        props: {
          wrap: "wrap",
          children: { type: DataText, props: { value: drop.detail } },
        },
      },
      {
        type: Table.Cell,
        props: {
          align: "end",
          wrap: "nowrap",
          children: { type: ChartNumber, props: { value: drop.droppedCount } },
        },
      },
      {
        type: Table.Cell,
        props: {
          align: "end",
          wrap: "nowrap",
          children: {
            type: TimestampText,
            props: { value: drop.lastSeenAt, freshness: "record" },
          },
        },
      },
    ],
  },
});

test("ParseDropsCard renders calm empty state when there are no parse drops", () => {
  expect(ParseDropsCard({ parseDrops: [] })).toMatchObject({
    type: Card,
    props: {
      title: statusText("parseDropsTitle", "ko"),
      children: {
        type: Table.Root,
        props: { empty: statusText("parseDropsEmpty", "ko") },
      },
    },
  });
});

test("ParseDropsCard renders source, stage, reason, count, and record timestamp when populated", () => {
  const drop = makeDrop();
  expect(ParseDropsCard({ parseDrops: [drop] })).toMatchObject({
    type: Card,
    props: {
      title: statusText("parseDropsTitle", "ko"),
      children: {
        type: Table.Root,
        props: {
          dense: "dense",
          children: [
            { type: Table.Head },
            { type: Table.Body, props: { children: [expectedDropRow(drop)] } },
          ],
        },
      },
    },
  });
});
