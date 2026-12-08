import { expect, test, vi } from "vitest";
import {
  Badge,
  DataText,
  Inline,
  SegmentedControl,
  Stack,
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
  parseInputValue,
  type EntityId,
  type InputValue,
} from "../../../shared/lib";
import { researchText } from "../messages";
import { ComparisonPanel, type MarketFilter } from "./ComparisonGridPanel";
import { ScoredReviewCell, missingDataLabels } from "./ComparisonReviewCells";

const textVal = (
  raw: "82.4" | "91" | "+14.2" | "-6.5" | "2025",
): QuantScoresView["totalScore"] => {
  const parsed = parseFreeText(raw);
  return parsed.kind === "err" ? expect.unreachable() : parsed.value;
};

const inputVal = (raw: MarketFilter): InputValue => {
  const parsed = parseInputValue(raw);
  return parsed.kind === "err" ? expect.unreachable() : parsed.value;
};

const makeScores = (
  grade: RecommendationGradeView,
  vsWeakestHolding: QuantScoresView["vsWeakestHolding"],
): QuantScoresView => ({
  totalScore: textVal("82.4"),
  percentileRank: textVal("91"),
  qualityScore: textVal("82.4"),
  valueScore: textVal("82.4"),
  growthScore: textVal("82.4"),
  momentumScore: textVal("82.4"),
  tier: grade === "strongRecommend" ? "priorityReview" : "cautionNeeded",
  grade,
  vsWeakestHolding,
  swapHint: grade === "strongRecommend" ? "considerSwap" : "none",
  caution: grade === "avoid" ? "operatingCashLoss" : null,
  fiscalYear: textVal("2025"),
});

const makeRow = (input: {
  readonly code: "005930" | "NVDA" | "AAPL";
  readonly name: "Samsung" | "NVIDIA" | "Apple";
  readonly market: CandidateMarketView;
  readonly role: QuantComparisonRowView["role"];
  readonly data: QuantComparisonRowView["data"];
  readonly scores: QuantScoresView | null;
}): QuantComparisonRowView => {
  const sym = parseEntityId(input.code);
  const name = parseFreeText(input.name);
  if (sym.kind === "err" || name.kind === "err") return expect.unreachable();
  return {
    symbol: sym.value,
    displayName: name.value,
    market: input.market,
    role: input.role,
    detail: "available",
    data: input.data,
    scores: input.scores,
  };
};

const rows: readonly QuantComparisonRowView[] = [
  makeRow({
    code: "005930",
    name: "Samsung",
    market: "kr",
    role: "held",
    data: "scored",
    scores: makeScores("positiveReview", null),
  }),
  makeRow({
    code: "NVDA",
    name: "NVIDIA",
    market: "us",
    role: "candidate",
    data: "scored",
    scores: makeScores("strongRecommend", textVal("+14.2")),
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

const expectedFilterBar = {
  type: Inline,
  props: {
    children: [
      { type: Text, props: { children: researchText.marketFilterLabel } },
      {
        type: SegmentedControl,
        props: {
          label: researchText.marketFilterLabel,
          value: inputVal("all"),
          options: [
            { value: inputVal("all"), label: researchText.marketAll },
            { value: inputVal("kr"), label: researchText.marketKr },
            { value: inputVal("us"), label: researchText.marketUs },
          ],
        },
      },
    ],
  },
};

test("ComparisonPanel renders SegmentedControl with marketFilterLabel and filters rows", () => {
  const open = vi.fn<(symbol: EntityId) => void>();
  const onSelectMarket = vi.fn<(market: MarketFilter) => void>();
  const usOnly = rows.filter((row) => row.market === "us");
  const krOnly = rows.filter((row) => row.market === "kr");
  expect(
    ComparisonPanel({ rows, selectedMarket: "all", onSelectMarket, open }),
  ).toMatchObject({
    type: Stack,
    props: { children: [expectedFilterBar, { props: { rows } }] },
  });
  expect(
    ComparisonPanel({ rows, selectedMarket: "us", onSelectMarket, open }),
  ).toMatchObject({
    type: Stack,
    props: { children: [{ type: Inline }, { props: { rows: usOnly } }] },
  });
  expect(
    ComparisonPanel({
      rows: krOnly,
      selectedMarket: "us",
      onSelectMarket,
      open,
    }),
  ).toMatchObject({
    type: Stack,
    props: {
      children: [
        { type: Inline },
        { type: Text, props: { children: researchText.filteredMarketEmpty } },
      ],
    },
  });
});

test("ScoredReviewCell renders candidate grade and weakest-holding delta", () => {
  expect(
    ScoredReviewCell({
      role: "candidate",
      scores: makeScores("strongRecommend", textVal("+14.2")),
    }),
  ).toMatchObject({
    type: Stack,
    props: {
      children: [
        {
          type: Inline,
          props: {
            children: [
              {
                props: {
                  children: [
                    { props: { grade: "strongRecommend" } },
                    { props: { children: researchText.tierPriorityReview } },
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
              {
                props: {
                  children: [
                    { props: { children: researchText.vsWeakestPrefix } },
                    { type: DataText, props: { value: textVal("+14.2") } },
                    { props: { children: researchText.vsWeakestSuffix } },
                  ],
                },
              },
            ],
          },
        },
        { type: Inline },
      ],
    },
  });
});

test("ScoredReviewCell hides weakest-holding delta for held rows and maps secContactMissing", () => {
  expect(
    ScoredReviewCell({
      role: "held",
      scores: makeScores("avoid", textVal("-6.5")),
    }),
  ).toMatchObject({
    type: Stack,
    props: {
      children: [
        {
          type: Inline,
          props: {
            children: [
              {
                props: {
                  children: [{ props: { grade: "avoid" } }, { type: Text }],
                },
              },
              [],
              {
                props: {
                  children: [
                    { props: { children: researchText.percentilePrefix } },
                    { type: DataText, props: { value: textVal("91") } },
                    { props: { children: researchText.percentileSuffix } },
                  ],
                },
              },
            ],
          },
        },
        { type: Inline },
      ],
    },
  });
  expect(missingDataLabels.secContactMissing).toBe(
    researchText.dataSecContactMissing,
  );
});
