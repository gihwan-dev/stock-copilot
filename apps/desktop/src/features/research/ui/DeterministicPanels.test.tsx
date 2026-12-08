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
  RecommendationGradeView,
} from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  type EntityId,
} from "../../../shared/lib";
import { researchText } from "../messages";
import { ScoredReviewCell, missingDataLabels } from "./ComparisonReviewCells";
import { ComparisonPanel, type MarketFilter } from "./ComparisonGridPanel";

const makeText = (
  raw: "82.4" | "91" | "85" | "78" | "80" | "88" | "+14.2" | "-6.5" | "2025",
): QuantScoresView["totalScore"] => {
  const parsed = parseFreeText(raw);
  if (parsed.kind === "err") return expect.unreachable();
  return parsed.value;
};

type RowInput = {
  readonly code: "000660" | "005930" | "NVDA" | "AAPL";
  readonly name: "SK Hynix" | "Samsung" | "NVIDIA" | "Apple";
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

const makeScores = (
  grade: RecommendationGradeView,
  vsWeakestHolding: QuantScoresView["vsWeakestHolding"],
): QuantScoresView => ({
  totalScore: makeText("82.4"),
  percentileRank: makeText("91"),
  qualityScore: makeText("85"),
  valueScore: makeText("78"),
  growthScore: makeText("80"),
  momentumScore: makeText("88"),
  tier: grade === "strongRecommend" ? "priorityReview" : "cautionNeeded",
  grade,
  vsWeakestHolding,
  swapHint: grade === "strongRecommend" ? "considerSwap" : "none",
  caution: grade === "avoid" ? "operatingCashLoss" : null,
  fiscalYear: makeText("2025"),
});

const mixedRows = (): readonly QuantComparisonRowView[] => [
  makeRow({
    code: "005930",
    name: "Samsung",
    market: "kr",
    role: "held",
    data: "scored",
    scores: makeScores("positiveReview", makeText("+14.2")),
  }),
  makeRow({
    code: "NVDA",
    name: "NVIDIA",
    market: "us",
    role: "candidate",
    data: "scored",
    scores: makeScores("strongRecommend", makeText("+14.2")),
  }),
  makeRow({
    code: "AAPL",
    name: "Apple",
    market: "us",
    role: "candidate",
    data: "secContactMissing",
    scores: null,
  }),
];

test("ComparisonPanel filters rows across all, KR, and US markets", () => {
  const open = vi.fn<(symbol: EntityId) => void>();
  const onSelectMarket = vi.fn<(market: MarketFilter) => void>();
  const rows = mixedRows();

  const allView = ComparisonPanel({
    rows,
    selectedMarket: "all",
    onSelectMarket,
    open,
  });
  expect(allView).toMatchObject({
    type: Stack,
    props: {
      children: [
        { props: { rows, selectedMarket: "all" } },
        { props: { rows } },
      ],
    },
  });

  const usView = ComparisonPanel({
    rows,
    selectedMarket: "us",
    onSelectMarket,
    open,
  });
  expect(usView).toMatchObject({
    type: Stack,
    props: {
      children: [
        { props: { selectedMarket: "us" } },
        { props: { rows: rows.filter((row) => row.market === "us") } },
      ],
    },
  });

  const emptyUsView = ComparisonPanel({
    rows: rows.filter((row) => row.market === "kr"),
    selectedMarket: "us",
    onSelectMarket,
    open,
  });
  expect(emptyUsView).toMatchObject({
    type: Stack,
    props: {
      children: [
        { props: { selectedMarket: "us" } },
        { type: Text, props: { children: researchText.filteredMarketEmpty } },
      ],
    },
  });
});

test("ScoredReviewCell renders strong recommendation grade and relative delta", () => {
  const strong = ScoredReviewCell({
    scores: makeScores("strongRecommend", makeText("+14.2")),
  });
  expect(strong).toMatchObject({
    type: Stack,
    props: {
      children: [
        {
          type: Inline,
          props: {
            wrap: "wrap",
            children: [
              {
                type: Inline,
                props: {
                  wrap: "nowrap",
                  children: [
                    { props: { grade: "strongRecommend" } },
                    {
                      type: Text,
                      props: { children: researchText.tierPriorityReview },
                    },
                  ],
                },
              },
              {
                type: Badge,
                props: {
                  tone: "primary",
                  children: researchText.swapHintBadge,
                },
              },
              { props: { scores: { vsWeakestHolding: makeText("+14.2") } } },
            ],
          },
        },
        { type: Inline, props: { wrap: "wrap" } },
      ],
    },
  });
});

test("ScoredReviewCell separates avoid caution and secContactMissing copy", () => {
  const avoid = ScoredReviewCell({
    scores: makeScores("avoid", makeText("-6.5")),
  });
  expect(avoid).toMatchObject({
    type: Stack,
    props: {
      children: [
        {
          type: Inline,
          props: {
            children: [
              {
                type: Inline,
                props: {
                  children: [{ props: { grade: "avoid" } }, { type: Text }],
                },
              },
              [],
              { props: { scores: { vsWeakestHolding: makeText("-6.5") } } },
            ],
          },
        },
        {
          type: Inline,
          props: {
            children: [
              {
                type: Inline,
                props: {
                  children: {
                    type: Text,
                    props: { children: researchText.cautionOperatingCashLoss },
                  },
                },
              },
              {
                type: Inline,
                props: {
                  children: [
                    { type: Text },
                    { type: DataText, props: { value: makeText("2025") } },
                    { type: Text },
                  ],
                },
              },
            ],
          },
        },
      ],
    },
  });
  expect(missingDataLabels.secContactMissing).toBe(
    researchText.dataSecContactMissing,
  );
  expect(Table.Cell).toBeDefined();
});
