import { expect, test } from "vitest";
import { Card, Table } from "../../../shared/ds";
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

test("ParseDropsCard renders calm empty state when there are no parse drops", () => {
  expect(ParseDropsCard({ parseDrops: [] })).toMatchObject({
    type: Card,
    props: {
      title: statusText("parseDropsTitle", "ko"),
      meta: undefined,
      children: {
        type: Table.Root,
        props: { empty: statusText("parseDropsEmpty", "ko") },
      },
    },
  });
});

test("ParseDropsCard renders source, stage, reason, count, caption, meta badge, and record timestamp when populated", () => {
  const drop = makeDrop();
  const total = parseChartDecimal("4");
  if (total.kind === "err") return expect.unreachable();
  expect(
    ParseDropsCard({ parseDrops: [drop], totalDropped: total.value }),
  ).toMatchObject({
    type: Card,
    props: {
      title: statusText("parseDropsTitle", "ko"),
      meta: { props: { parseDrops: [drop], totalDropped: total.value } },
      children: {
        type: Table.Root,
        props: {
          caption: statusText("parseDropsTitle", "ko"),
          dense: "dense",
          children: [
            { type: Table.Head },
            {
              type: Table.Body,
              props: {
                children: [{ props: { row: drop } }],
              },
            },
          ],
        },
      },
    },
  });
});
