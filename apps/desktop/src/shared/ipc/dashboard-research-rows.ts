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
export type ReviewTierView =
  "priorityReview" | "watchPending" | "cautionNeeded";
type SwapHintView = "considerSwap" | "none";
export type LayerBadgeToneView = "primary" | "neutral" | "alert";

export type ComparisonDataView =
  | "scored"
  | "keyMissing"
  | "noFinancials"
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
  readonly swapHint: SwapHintView;
  readonly caution: CautionCodeView | null;
  readonly fiscalYear: FreeText;
};

export type QuantComparisonRowView = {
  readonly symbol: EntityId;
  readonly displayName: FreeText;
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

const quantScores = z.object({
  totalScore: freeTextSchema,
  percentileRank: freeTextSchema,
  qualityScore: freeTextSchema,
  valueScore: freeTextSchema,
  growthScore: freeTextSchema,
  momentumScore: freeTextSchema,
  tier: z.enum(["priorityReview", "watchPending", "cautionNeeded"]),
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
});

export const comparisonRow = z
  .object({
    symbol: chatIdSchema,
    displayName: freeTextSchema,
    role: z.enum(["held", "candidate"]),
    detail: z.enum(["available", "unavailable"]).default("unavailable"),
    data: z.enum([
      "scored",
      "keyMissing",
      "noFinancials",
      "notCollected",
      "shortHistory",
      "fetchFailed",
      "deferred",
    ]),
    scores: quantScores.nullable().default(null),
  })
  .transform((row): QuantComparisonRowView =>
    row.data === "scored" && row.scores === null
      ? { ...row, data: "fetchFailed" }
      : row,
  );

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
