import type {
  CandidateMarketView,
  QuantComparisonRowView,
  QuantScoresView,
  RecommendationGradeView,
  ResearchEntryView,
} from "../../../shared/ipc";
import { parseFreeText, type FreeText } from "../../../shared/lib";

export type ScoredCandidateRow = QuantComparisonRowView & {
  readonly scores: QuantScoresView;
};

export type FactorKey = "quality" | "value" | "growth" | "momentum";

export type FactorReading = {
  readonly key: FactorKey;
  readonly score: FreeText;
};

type TopTwoFactors = {
  readonly first: FactorReading;
  readonly second: FactorReading;
};

const gradeOrder: readonly RecommendationGradeView[] = [
  "strongRecommend",
  "positiveReview",
  "neutralWatch",
  "cautiousHold",
  "avoid",
];

const recommendedGrades: readonly RecommendationGradeView[] = [
  "strongRecommend",
  "positiveReview",
];

const maxFocusCount = 3;

const isScoredRow = (
  row: QuantComparisonRowView,
): readonly ScoredCandidateRow[] =>
  row.scores === null ? [] : [{ ...row, scores: row.scores }];

const sortScoredByGrade = (
  rows: readonly ScoredCandidateRow[],
): readonly ScoredCandidateRow[] =>
  gradeOrder.flatMap((grade) =>
    rows.filter((row) => row.scores.grade === grade),
  );

export const partitionComparisonRows = (
  rows: readonly QuantComparisonRowView[],
): {
  readonly candidateRows: readonly QuantComparisonRowView[];
  readonly heldRows: readonly QuantComparisonRowView[];
} => {
  const rawCandidates = rows.filter((row) => row.role === "candidate");
  const scoredCandidates = sortScoredByGrade(
    rawCandidates.flatMap(isScoredRow),
  );
  const unscoredCandidates = rawCandidates.filter((row) => row.scores === null);
  const rawHeld = rows.filter((row) => row.role === "held");
  const scoredHeld = sortScoredByGrade(rawHeld.flatMap(isScoredRow));
  const unscoredHeld = rawHeld.filter((row) => row.scores === null);
  return {
    candidateRows: [...scoredCandidates, ...unscoredCandidates],
    heldRows: [...scoredHeld, ...unscoredHeld],
  };
};

export const selectFocusCandidates = (
  candidateRows: readonly QuantComparisonRowView[],
): {
  readonly kind: "recommended" | "watchOnly" | "unscored";
  readonly items: readonly ScoredCandidateRow[];
} => {
  const scored = sortScoredByGrade(candidateRows.flatMap(isScoredRow));
  if (scored.length === 0) return { kind: "unscored", items: [] };
  const recommended = scored
    .filter((row) => recommendedGrades.includes(row.scores.grade))
    .slice(0, maxFocusCount);
  if (recommended.length > 0)
    return { kind: "recommended", items: recommended };
  return { kind: "watchOnly", items: [] };
};

const padDecimalScore = (raw: FreeText): FreeText => {
  const parts = raw.trim().split(".");
  const whole = parts.at(0) ?? "";
  const fraction = parts.at(1) ?? "";
  const normalized = `${whole.padStart(4, "0")}.${fraction.padEnd(4, "0")}`;
  const parsed = parseFreeText(normalized);
  return parsed.kind === "ok" ? parsed.value : raw;
};

const pickStronger = (
  best: FactorReading,
  next: FactorReading,
): FactorReading =>
  padDecimalScore(next.score) > padDecimalScore(best.score) ? next : best;

export const topTwoFactors = (scores: QuantScoresView): TopTwoFactors => {
  const quality: FactorReading = {
    key: "quality",
    score: scores.qualityScore,
  };
  const value: FactorReading = {
    key: "value",
    score: scores.valueScore,
  };
  const growth: FactorReading = {
    key: "growth",
    score: scores.growthScore,
  };
  const momentum: FactorReading = {
    key: "momentum",
    score: scores.momentumScore,
  };
  const rest = [value, growth, momentum] as const;
  const first = rest.reduce(pickStronger, quality);
  const remaining = [quality, value, growth, momentum].filter(
    (item) => item.key !== first.key,
  );
  const fallbackSecond = remaining.at(0) ?? value;
  const second = remaining.slice(1).reduce(pickStronger, fallbackSecond);
  return { first, second };
};

export const hasPositiveDelta = (delta: FreeText | null): "yes" | "no" => {
  const trimmed = delta?.trim() ?? "";
  return trimmed.startsWith("+") && /[1-9]/u.test(trimmed) ? "yes" : "no";
};

export const uniqueFiscalYears = (
  rows: readonly QuantComparisonRowView[],
): readonly FreeText[] =>
  rows
    .flatMap(isScoredRow)
    .map((row) => row.scores.fiscalYear)
    .filter(
      (year, index, all) =>
        year.trim().length > 0 && all.indexOf(year) === index,
    );

export const matchEntryForRow = (
  entries: readonly ResearchEntryView[],
  row: QuantComparisonRowView,
): ResearchEntryView | undefined =>
  entries.find((entry) => entry.symbol === row.symbol);

export const filterUnmatchedEntries = (
  entries: readonly ResearchEntryView[],
  focusItems: readonly ScoredCandidateRow[],
): readonly ResearchEntryView[] => {
  const focusSymbols = focusItems.map((item) => item.symbol);
  return entries.filter(
    (entry) => entry.symbol === null || !focusSymbols.includes(entry.symbol),
  );
};

export const filterEntriesByMarket = (
  entries: readonly ResearchEntryView[],
  allRows: readonly QuantComparisonRowView[],
  selectedMarket: "all" | CandidateMarketView,
): readonly ResearchEntryView[] => {
  if (selectedMarket === "all") return entries;
  return entries.filter(({ symbol }) => {
    if (symbol === null) return true;
    const market =
      allRows.find((row) => row.symbol === symbol)?.market ??
      (/^[0-9A-Z]{6}$/u.test(symbol) && /\d/u.test(symbol) ? "kr" : "us");
    return market === selectedMarket;
  });
};
