import { expect, test, vi } from "vitest";
import {
  Badge,
  DataText,
  Inline,
  Stack,
  Table,
  Text,
} from "../../../shared/ds";
import type {
  CandidateMarketView,
  QuantComparisonRowView,
  QuantScoresView,
} from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  type EntityId,
} from "../../../shared/lib";
import { researchText } from "../messages";
import { formatSymbolWithMarket } from "./CandidateFocusPanel";
import { ComparisonTable, FiscalFootnote } from "./DeterministicPanels";

const makeScore = (
  raw: "82.4" | "91" | "85" | "78" | "80" | "88" | "2025",
): QuantScoresView["totalScore"] => {
  const parsed = parseFreeText(raw);
  if (parsed.kind === "err") return expect.unreachable();
  return parsed.value;
};

type RowInput = {
  readonly code: "000660" | "005930";
  readonly name: "SK Hynix" | "Samsung";
  readonly market: CandidateMarketView;
  readonly role: QuantComparisonRowView["role"];
  readonly data: QuantComparisonRowView["data"];
  readonly scores: QuantScoresView | null;
};

const makeRow = (input: RowInput): QuantComparisonRowView => {
  const symbol = parseEntityId(input.code);
  const displayName = parseFreeText(input.name);
  if (symbol.kind === "err" || displayName.kind === "err")
    return expect.unreachable();
  return {
    symbol: symbol.value,
    displayName: displayName.value,
    market: input.market,
    role: input.role,
    detail: "available",
    data: input.data,
    scores: input.scores,
  };
};

const sampleScores = (): QuantScoresView => ({
  totalScore: makeScore("82.4"),
  percentileRank: makeScore("91"),
  qualityScore: makeScore("85"),
  valueScore: makeScore("78"),
  growthScore: makeScore("80"),
  momentumScore: makeScore("88"),
  tier: "priorityReview",
  grade: "strongRecommend",
  vsWeakestHolding: null,
  swapHint: "considerSwap",
  caution: "shortTermOverheated",
  fiscalYear: makeScore("2025"),
});

const emptyCell = {
  type: Table.Cell,
  props: {
    align: "end",
    children: {
      type: Text,
      props: { tone: "ink-muted", children: researchText.scoreEmpty },
    },
  },
};

const deferredReviewCell = {
  type: Table.Cell,
  props: {
    wrap: "wrap",
    children: {
      type: Inline,
      props: {
        wrap: "wrap",
        children: [
          {
            type: Badge,
            props: { tone: "neutral", children: researchText.noData },
          },
          {
            type: Text,
            props: { tone: "ink-muted", children: researchText.dataDeferred },
          },
        ],
      },
    },
  },
};

const deferredRow = makeRow({
  code: "000660",
  name: "SK Hynix",
  market: "kr",
  role: "candidate",
  data: "deferred",
  scores: null,
});

const deferredHeaderCell = {
  type: Table.RowHeader,
  props: {
    wrap: "wrap",
    children: {
      type: Stack,
      props: {
        gap: "space-1",
        children: [
          {
            type: DataText,
            props: {
              value: deferredRow.displayName,
              variant: "emphasis",
            },
          },
          {
            type: DataText,
            props: {
              value: formatSymbolWithMarket(deferredRow),
              variant: "code",
            },
          },
        ],
      },
    },
  },
};

test("ComparisonTable places dashes in numeric columns and renders streamlined instrument header", () => {
  const open = vi.fn<(symbol: EntityId) => void>();
  expect(ComparisonTable({ rows: [deferredRow], open })).toMatchObject({
    type: Table.Root,
    props: {
      caption: researchText.comparisonCaption,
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
                    deferredHeaderCell,
                    emptyCell,
                    emptyCell,
                    emptyCell,
                    emptyCell,
                    emptyCell,
                    deferredReviewCell,
                  ],
                },
              },
            ],
          },
        },
      ],
    },
  });
});

const scoredRow = makeRow({
  code: "005930",
  name: "Samsung",
  market: "kr",
  role: "held",
  data: "scored",
  scores: sampleScores(),
});

test("ComparisonTable renders scored rows with custom caption", () => {
  const open = vi.fn<(symbol: EntityId) => void>();
  expect(
    ComparisonTable({
      rows: [scoredRow],
      caption: researchText.heldComparisonCaption,
      open,
    }),
  ).toMatchObject({
    type: Table.Root,
    props: {
      caption: researchText.heldComparisonCaption,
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
                    { type: Table.RowHeader, props: { wrap: "wrap" } },
                    {
                      type: Table.Cell,
                      props: {
                        align: "end",
                        children: {
                          type: DataText,
                          props: { value: sampleScores().totalScore },
                        },
                      },
                    },
                    { type: Table.Cell, props: { align: "end" } },
                    { type: Table.Cell, props: { align: "end" } },
                    { type: Table.Cell, props: { align: "end" } },
                    { type: Table.Cell, props: { align: "end" } },
                    { type: Table.Cell, props: { wrap: "wrap" } },
                  ],
                },
              },
            ],
          },
        },
      ],
    },
  });
});

test("FiscalFootnote consolidates annual report year or falls back to generic label", () => {
  expect(FiscalFootnote({ rows: [scoredRow] })).toMatchObject({
    type: DataText,
    props: {
      variant: "caption",
      value: `${researchText.fiscalFootnotePrefix}2025${researchText.fiscalFootnoteSuffix}`,
    },
  });
  expect(FiscalFootnote({ rows: [deferredRow] })).toMatchObject({
    type: Text,
    props: { children: researchText.fiscalFootnoteGeneric },
  });
});
