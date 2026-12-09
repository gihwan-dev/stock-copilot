import { expect, test, vi } from "vitest";
import { Section, Stack, Text } from "../../../shared/ds";
import type {
  CandidateMarketView,
  QuantComparisonRowView,
  QuantScoresView,
  RecommendationGradeView,
  ResearchEntryView,
} from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  type EntityId,
  type ExternalUrl,
} from "../../../shared/lib";
import { researchText } from "../messages";
import {
  filterUnmatchedEntries,
  partitionComparisonRows,
  selectFocusCandidates,
  topTwoFactors,
  uniqueFiscalYears,
} from "../model/candidate-view";
import { CandidateFocusPanel } from "./CandidateFocusPanel";

const textVal = (
  raw: "82.4" | "91" | "100.0" | "96" | "71" | "9.5" | "+14.2" | "2025",
): QuantScoresView["totalScore"] => {
  const parsed = parseFreeText(raw);
  return parsed.kind === "err" ? expect.unreachable() : parsed.value;
};

const makeScores = (
  grade: RecommendationGradeView,
  vsWeakestHolding: QuantScoresView["vsWeakestHolding"],
): QuantScoresView => ({
  totalScore: textVal("82.4"),
  percentileRank: textVal("91"),
  qualityScore: textVal("71"),
  valueScore: textVal("96"),
  growthScore: textVal("100.0"),
  momentumScore: textVal("9.5"),
  tier: grade === "strongRecommend" ? "priorityReview" : "cautionNeeded",
  grade,
  vsWeakestHolding,
  swapHint: grade === "strongRecommend" ? "considerSwap" : "none",
  caution: null,
  fiscalYear: textVal("2025"),
});

const makeRow = (input: {
  readonly code: "005930" | "NVDA" | "AAPL" | "MSFT";
  readonly name: "Samsung" | "NVIDIA" | "Apple" | "Microsoft";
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

const sampleRows: readonly QuantComparisonRowView[] = [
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

test("candidate view model separates candidates before held rows, ranks top factors, and filters entries", () => {
  const { candidateRows, heldRows } = partitionComparisonRows(sampleRows);
  expect(candidateRows.map((row) => row.symbol)).toEqual(["NVDA", "AAPL"]);
  expect(heldRows.map((row) => row.symbol)).toEqual(["005930"]);
  expect(uniqueFiscalYears(sampleRows)).toEqual([textVal("2025")]);

  const factors = topTwoFactors(makeScores("strongRecommend", null));
  expect(factors.first.key).toBe("growth");
  expect(factors.second.key).toBe("value");

  const focus = selectFocusCandidates(candidateRows);
  expect(focus.kind).toBe("recommended");
  expect(focus.items.map((item) => item.symbol)).toEqual(["NVDA"]);

  const watchOnly = selectFocusCandidates([
    makeRow({
      code: "MSFT",
      name: "Microsoft",
      market: "us",
      role: "candidate",
      data: "scored",
      scores: makeScores("neutralWatch", null),
    }),
  ]);
  expect(watchOnly.kind).toBe("watchOnly");

  const body = parseFreeText("summary body");
  const nvdaSym = parseEntityId("NVDA");
  const msftSym = parseEntityId("MSFT");
  if (body.kind === "err" || nvdaSym.kind === "err" || msftSym.kind === "err")
    return expect.unreachable();
  const entries: readonly ResearchEntryView[] = [
    {
      symbol: nvdaSym.value,
      displayName: null,
      detail: "available",
      body: body.value,
    },
    {
      symbol: msftSym.value,
      displayName: null,
      detail: "available",
      body: body.value,
    },
  ];
  expect(
    filterUnmatchedEntries(entries, focus.items).map((entry) => entry.symbol),
  ).toEqual(["MSFT"]);
});

test("CandidateFocusPanel shows recommended section or single-line watch and unscored verdicts", () => {
  const open = vi.fn<(symbol: EntityId) => void>();
  const reveal = vi.fn<(number: EntityId) => void>();
  const onOpenLink = vi.fn<(url: ExternalUrl) => void>();
  const { candidateRows } = partitionComparisonRows(sampleRows);
  expect(
    CandidateFocusPanel({
      candidateRows,
      entries: [],
      citations: [],
      open,
      reveal,
      onOpenLink,
    }),
  ).toMatchObject({
    type: Section,
    props: {
      title: researchText.focusHeading,
      children: { type: Stack },
    },
  });
  expect(
    CandidateFocusPanel({
      candidateRows: [
        makeRow({
          code: "MSFT",
          name: "Microsoft",
          market: "us",
          role: "candidate",
          data: "scored",
          scores: makeScores("neutralWatch", null),
        }),
      ],
      entries: [],
      citations: [],
      open,
      reveal,
      onOpenLink,
    }),
  ).toMatchObject({
    type: Text,
    props: { children: researchText.focusEmptyVerdict },
  });
  expect(
    CandidateFocusPanel({
      candidateRows: candidateRows.filter((row) => row.scores === null),
      entries: [],
      citations: [],
      open,
      reveal,
      onOpenLink,
    }),
  ).toMatchObject({
    type: Text,
    props: { children: researchText.focusUnscoredVerdict },
  });
});
