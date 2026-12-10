import { z } from "zod";
import {
  chatIdSchema,
  freeTextSchema,
  parseChartDecimal,
  type ChartDecimal,
  type EntityId,
  type FreeText,
} from "../lib";

type QuantRoleView = "held" | "candidate";
export type CandidateMarketView = "kr" | "us";
type ReviewTierView = "priorityReview" | "watchPending" | "cautionNeeded";
export type RecommendationGradeView =
  | "strongRecommend"
  | "positiveReview"
  | "neutralWatch"
  | "cautiousHold"
  | "avoid";
type SwapHintView = "considerSwap" | "none";
export type LayerBadgeToneView = "primary" | "neutral" | "alert";

export type ComparisonDataView =
  | "scored"
  | "keyMissing"
  | "secContactMissing"
  | "noFinancials"
  | "financialFormat"
  | "notCollected"
  | "shortHistory"
  | "fetchFailed"
  | "deferred";

export type CautionCodeView =
  | "insufficientData"
  | "marketWarning"
  | "lowLiquidity"
  | "financialDistress"
  | "creditOverheat"
  | "excessiveDilution"
  | "earningsIllusion"
  | "weakQuality"
  | "operatingCashLoss"
  | "overvalued"
  | "shortTermOverheated"
  | "highCreditOrShort"
  | "dilutionWarning"
  | "brokenTrend";

export type LayerStatusView =
  | "macroTailwind"
  | "macroNeutral"
  | "macroHeadwind"
  | "macroKeyMissing"
  | "macroUnavailable"
  | "disclosureReview"
  | "noDisclosure";

export type MacroFactorKindView =
  "longRate" | "usdKrw" | "oilPrice" | "volatility";

export type QuantScoresView = {
  readonly totalScore: FreeText;
  readonly percentileRank: FreeText;
  readonly qualityScore: FreeText;
  readonly valueScore: FreeText;
  readonly growthScore: FreeText;
  readonly momentumScore: FreeText;
  readonly tier: ReviewTierView;
  readonly grade: RecommendationGradeView;
  readonly vsWeakestHolding: FreeText | null;
  readonly swapHint: SwapHintView;
  readonly caution: CautionCodeView | null;
  readonly fiscalYear: FreeText;
};

export type QuantComparisonRowView = {
  readonly symbol: EntityId;
  readonly displayName: FreeText;
  readonly market: CandidateMarketView;
  readonly role: QuantRoleView;
  readonly detail: "available" | "unavailable";
  readonly data: ComparisonDataView;
  readonly scores: QuantScoresView | null;
};

export type MacroFactorView = {
  readonly kind: MacroFactorKindView;
  readonly latest: FreeText;
  readonly zScore: FreeText;
  readonly asOf: FreeText;
};

export type ResearchLayerCardView = {
  readonly status: LayerStatusView;
  readonly heldCount: ChartDecimal;
  readonly factors: readonly MacroFactorView[];
  readonly metrics: readonly FreeText[];
};

const fallbackGradeFromTier = (
  tier: ReviewTierView,
): RecommendationGradeView => {
  switch (tier) {
    case "priorityReview":
      return "strongRecommend";
    case "watchPending":
      return "neutralWatch";
    case "cautionNeeded":
      return "cautiousHold";
  }
};

const inferRowMarket = (symbol: EntityId): CandidateMarketView => {
  const trimmed = symbol.trim();
  if (/^\d[0-9A-Za-z]{5}$/u.test(trimmed)) return "kr";
  if (/[A-Za-z]/u.test(trimmed)) return "us";
  return "kr";
};

const quantScores = z
  .object({
    totalScore: freeTextSchema,
    percentileRank: freeTextSchema,
    qualityScore: freeTextSchema,
    valueScore: freeTextSchema,
    growthScore: freeTextSchema,
    momentumScore: freeTextSchema,
    tier: z.enum(["priorityReview", "watchPending", "cautionNeeded"]),
    grade: z
      .enum([
        "strongRecommend",
        "positiveReview",
        "neutralWatch",
        "cautiousHold",
        "avoid",
      ])
      .optional(),
    vsWeakestHolding: freeTextSchema.nullable().optional().default(null),
    swapHint: z.enum(["considerSwap", "none"]).default("none"),
    caution: z
      .enum([
        "insufficientData",
        "marketWarning",
        "lowLiquidity",
        "financialDistress",
        "creditOverheat",
        "excessiveDilution",
        "earningsIllusion",
        "weakQuality",
        "operatingCashLoss",
        "overvalued",
        "shortTermOverheated",
        "highCreditOrShort",
        "dilutionWarning",
        "brokenTrend",
      ])
      .nullable()
      .default(null),
    fiscalYear: freeTextSchema,
  })
  .transform((parsed): QuantScoresView => ({
    totalScore: parsed.totalScore,
    percentileRank: parsed.percentileRank,
    qualityScore: parsed.qualityScore,
    valueScore: parsed.valueScore,
    growthScore: parsed.growthScore,
    momentumScore: parsed.momentumScore,
    tier: parsed.tier,
    grade: parsed.grade ?? fallbackGradeFromTier(parsed.tier),
    vsWeakestHolding: parsed.vsWeakestHolding,
    swapHint: parsed.swapHint,
    caution: parsed.caution,
    fiscalYear: parsed.fiscalYear,
  }));

export const comparisonRow = z
  .object({
    symbol: chatIdSchema,
    displayName: freeTextSchema,
    market: z.enum(["kr", "us"]).optional(),
    role: z.enum(["held", "candidate"]),
    detail: z.enum(["available", "unavailable"]).default("unavailable"),
    data: z.enum([
      "scored",
      "keyMissing",
      "secContactMissing",
      "noFinancials",
      "financialFormat",
      "notCollected",
      "shortHistory",
      "fetchFailed",
      "deferred",
    ]),
    scores: quantScores.nullable().default(null),
  })
  .transform((row): QuantComparisonRowView => {
    const resolved: QuantComparisonRowView = {
      symbol: row.symbol,
      displayName: row.displayName,
      market: row.market ?? inferRowMarket(row.symbol),
      role: row.role,
      detail: row.detail,
      data: row.data,
      scores: row.scores,
    };
    return resolved.data === "scored" && resolved.scores === null
      ? { ...resolved, data: "fetchFailed" }
      : resolved;
  });

const wireCount = z.unknown().transform((value, context): ChartDecimal => {
  const parsed = parseChartDecimal(
    typeof value === "number" && Number.isSafeInteger(value)
      ? String(value)
      : value,
  );
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "count" });
  return z.NEVER;
});

export const layerCard = z.object({
  status: z.enum([
    "macroTailwind",
    "macroNeutral",
    "macroHeadwind",
    "macroKeyMissing",
    "macroUnavailable",
    "disclosureReview",
    "noDisclosure",
  ]),
  heldCount: wireCount,
  factors: z
    .array(
      z.object({
        kind: z.enum(["longRate", "usdKrw", "oilPrice", "volatility"]),
        latest: freeTextSchema,
        zScore: freeTextSchema,
        asOf: freeTextSchema,
      }),
    )
    .default([]),
  metrics: z.array(freeTextSchema).default([]),
});
