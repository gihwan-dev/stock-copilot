import { expect, test, vi } from "vitest";
import { Badge, DataText, Inline, Table, Text } from "../../../shared/ds";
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
import {
  ComparisonTable,
  ResearchInstrumentAction,
} from "./DeterministicPanels";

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
      type: Inline,
      props: {
        justify: "between",
        wrap: "wrap",
        children: [
          {
            type: Inline,
            props: {
              wrap: "wrap",
              children: [
                {
                  type: Badge,
                  props: {
                    tone: "primary",
                    children: researchText.roleCandidate,
                  },
                },
                {
                  type: Badge,
                  props: { tone: "neutral", children: researchText.marketKr },
                },
                {
                  type: DataText,
                  props: {
                    value: deferredRow.displayName,
                    variant: "emphasis",
                  },
                },
                {
                  type: DataText,
                  props: { value: deferredRow.symbol, variant: "code" },
                },
              ],
            },
          },
          {
            type: ResearchInstrumentAction,
            props: { symbol: deferredRow.symbol },
          },
        ],
      },
    },
  },
};

test("ComparisonTable places dashes in numeric columns and wraps missing status in review column", () => {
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

test("ComparisonTable renders scored rows with right-aligned numeric scores and wrapped instrument/review cells", () => {
  const open = vi.fn<(symbol: EntityId) => void>();
  const scores = sampleScores();
  const scoredRow = makeRow({
    code: "005930",
    name: "Samsung",
    market: "kr",
    role: "held",
    data: "scored",
    scores,
  });
  expect(ComparisonTable({ rows: [scoredRow], open })).toMatchObject({
    type: Table.Root,
    props: {
      caption: researchText.comparisonCaption,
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
                          props: { value: scores.totalScore },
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
