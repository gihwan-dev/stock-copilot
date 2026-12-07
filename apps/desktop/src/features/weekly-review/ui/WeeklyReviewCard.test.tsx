import { expect, test, vi } from "vitest";
import { DataText, Text } from "../../../shared/ds";
import type { WeeklyFindingView } from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  type EntityId,
} from "../../../shared/lib";
import { weeklyReviewText } from "../messages";
import { FindingLine } from "./FindingLine";
import { WeeklyReviewCard } from "./WeeklyReviewCard";

const sampleInstrumentFinding = (): WeeklyFindingView => {
  const id = parseEntityId("instrument-cap-0");
  const target = parseFreeText("Samsung (005930)");
  const symbol = parseEntityId("005930");
  if (id.kind === "err" || target.kind === "err" || symbol.kind === "err") {
    return expect.unreachable();
  }
  return {
    id: id.value,
    kind: "instrument-cap",
    target: target.value,
    symbol: symbol.value,
    securityType: null,
    count: null,
  };
};

const sampleCountFinding = (): WeeklyFindingView => {
  const id = parseEntityId("sector-unassigned-holdings-1");
  const count = parseFreeText("3");
  if (id.kind === "err" || count.kind === "err") {
    return expect.unreachable();
  }
  return {
    id: id.value,
    kind: "sector-unassigned-holdings",
    target: null,
    symbol: null,
    securityType: null,
    count: count.value,
  };
};

test("FindingLine renders label, clickable instrument target, and body-sm typography", () => {
  const opened = vi.fn<(symbol: EntityId) => void>();
  const finding = sampleInstrumentFinding();
  const element = FindingLine({ item: finding, onOpenInstrument: opened });
  expect(element).toMatchObject({
    props: {
      children: [
        {
          type: Text,
          props: {
            variant: "body-sm",
            children: weeklyReviewText(
              "weeklyReview.finding.instrument-cap",
              "ko",
            ),
          },
        },
        {
          props: {
            target: finding.target,
            symbol: finding.symbol,
            onOpenInstrument: opened,
          },
        },
        [],
        [],
      ],
    },
  });
});

test("FindingLine renders unassigned count with body-sm alignment and WeeklyReviewCard exports cleanly", () => {
  const finding = sampleCountFinding();
  const countNode = FindingLine({ item: finding });
  expect(countNode).toMatchObject({
    props: {
      children: [
        {
          type: Text,
          props: {
            variant: "body-sm",
            children: weeklyReviewText(
              "weeklyReview.finding.sector-unassigned-holdings",
              "ko",
            ),
          },
        },
        { props: { symbol: null, target: null } },
        [],
        {
          props: {
            children: [
              {
                type: DataText,
                props: { variant: "body-sm", value: finding.count },
              },
              {
                type: Text,
                props: {
                  variant: "body-sm",
                  children: weeklyReviewText("weeklyReview.countUnit", "ko"),
                },
              },
            ],
          },
        },
      ],
    },
  });
  expect(typeof WeeklyReviewCard).toBe("function");
});
