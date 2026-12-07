import { expect, test } from "vitest";
import {
  Card,
  ChartNumber,
  DataText,
  Table,
  TimestampText,
} from "../../../shared/ds";
import type { AiUsageRow, CheckRecord } from "../../../shared/ipc";
import {
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
  parseTimestamp,
  text,
} from "../../../shared/lib";
import { statusText } from "../messages";
import { RecordsCard, UsageCard } from "./StatusTables";

const makeRecord = (): CheckRecord => {
  const id = parseEntityId("check-1");
  const at = parseTimestamp("2026-11-25T15:00:00+09:00");
  const check = parseFreeText(text("app.statusTitle", "ko"));
  const detail = parseFreeText(text("app.readySummary", "ko"));
  if (
    id.kind === "err" ||
    at.kind === "err" ||
    check.kind === "err" ||
    detail.kind === "err"
  ) {
    return expect.unreachable();
  }
  return {
    id: id.value,
    at: at.value,
    check: check.value,
    detail: detail.value,
  };
};

const makeUsage = (): AiUsageRow => {
  const id = parseEntityId("chat");
  const task = parseFreeText(text("nav.chat", "ko"));
  const tokens = parseChartDecimal("1250");
  const seconds = parseChartDecimal("18");
  if (
    id.kind === "err" ||
    task.kind === "err" ||
    tokens.kind === "err" ||
    seconds.kind === "err"
  ) {
    return expect.unreachable();
  }
  return {
    id: id.value,
    task: task.value,
    tokens: tokens.value,
    seconds: seconds.value,
  };
};

test("RecordsCard renders empty state when there are no check records", () => {
  expect(RecordsCard({ records: [] })).toMatchObject({
    type: Card,
    props: {
      title: statusText("recordsTitle", "ko"),
      children: {
        type: Table.Root,
        props: { empty: statusText("recordsEmpty", "ko") },
      },
    },
  });
});

test("RecordsCard renders timestamp, check kind, and detail rows when populated", () => {
  const record = makeRecord();
  expect(RecordsCard({ records: [record] })).toMatchObject({
    type: Card,
    props: {
      title: statusText("recordsTitle", "ko"),
      children: {
        type: Table.Root,
        props: {
          dense: "dense",
          children: [
            { type: Table.Head },
            {
              type: Table.Body,
              props: {
                children: [
                  {
                    type: Table.Row,
                    props: {
                      children: [
                        {
                          type: Table.RowHeader,
                          props: {
                            children: {
                              type: TimestampText,
                              props: { value: record.at },
                            },
                          },
                        },
                        {
                          type: Table.Cell,
                          props: {
                            children: {
                              type: DataText,
                              props: { value: record.check },
                            },
                          },
                        },
                        {
                          type: Table.Cell,
                          props: {
                            children: {
                              type: DataText,
                              props: { value: record.detail },
                            },
                          },
                        },
                      ],
                    },
                  },
                ],
              },
            },
          ],
        },
      },
    },
  });
});

test("UsageCard renders empty state when there are no AI usage rows", () => {
  expect(UsageCard({ usage: [] })).toMatchObject({
    type: Card,
    props: {
      title: statusText("usageTitle", "ko"),
      children: {
        type: Table.Root,
        props: { empty: statusText("usageEmpty", "ko") },
      },
    },
  });
});

test("UsageCard renders task name and right-aligned numeric usage cells when populated", () => {
  const usage = makeUsage();
  expect(UsageCard({ usage: [usage] })).toMatchObject({
    type: Card,
    props: {
      title: statusText("usageTitle", "ko"),
      children: {
        type: Table.Root,
        props: {
          dense: "dense",
          children: [
            { type: Table.Head },
            {
              type: Table.Body,
              props: {
                children: [
                  {
                    type: Table.Row,
                    props: {
                      children: [
                        {
                          type: Table.RowHeader,
                          props: {
                            children: {
                              type: DataText,
                              props: { value: usage.task },
                            },
                          },
                        },
                        {
                          type: Table.Cell,
                          props: {
                            align: "end",
                            children: {
                              type: ChartNumber,
                              props: { value: usage.tokens },
                            },
                          },
                        },
                        {
                          type: Table.Cell,
                          props: {
                            align: "end",
                            children: {
                              type: ChartNumber,
                              props: { value: usage.seconds },
                            },
                          },
                        },
                      ],
                    },
                  },
                ],
              },
            },
          ],
        },
      },
    },
  });
});
