import { z } from "zod";
import {
  externalUrlSchema,
  chatIdSchema,
  freeTextSchema,
  parseEntityId,
  type EntityId,
  type FreeText,
  type Result,
} from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import { settleWithSchema, wireOutcome, type IpcFailure } from "./schema";
import { wireTimestamp } from "./wire-values";

type QuantRoleView = "held" | "candidate";
export type ReviewTierView =
  "priorityReview" | "watchPending" | "cautionNeeded";
type SwapHintView = "considerSwap" | "none";
export type LayerBadgeToneView = "primary" | "neutral" | "alert";

export type QuantComparisonRowView = {
  readonly symbol: EntityId;
  readonly displayName: FreeText;
  readonly role: QuantRoleView;
  readonly detail: "available" | "unavailable";
  readonly totalScore: FreeText;
  readonly percentileRank: FreeText;
  readonly qualityScore: FreeText;
  readonly valueScore: FreeText;
  readonly growthScore: FreeText;
  readonly momentumScore: FreeText;
  readonly tier: ReviewTierView;
  readonly swapHint: SwapHintView;
  readonly cautionSummary: FreeText | null;
};

export type ResearchLayerCardView = {
  readonly headline: FreeText;
  readonly badgeLabel: FreeText;
  readonly tone: LayerBadgeToneView;
  readonly metrics: readonly FreeText[];
  readonly counterargument: FreeText;
  readonly revisitTrigger: FreeText;
};

const comparisonRow = z.object({
  symbol: chatIdSchema,
  displayName: freeTextSchema,
  role: z.enum(["held", "candidate"]),
  detail: z.enum(["available", "unavailable"]).default("unavailable"),
  totalScore: freeTextSchema,
  percentileRank: freeTextSchema,
  qualityScore: freeTextSchema,
  valueScore: freeTextSchema,
  growthScore: freeTextSchema,
  momentumScore: freeTextSchema,
  tier: z.enum(["priorityReview", "watchPending", "cautionNeeded"]),
  swapHint: z.enum(["considerSwap", "none"]).default("none"),
  cautionSummary: freeTextSchema.nullable().default(null),
});

const layerCard = z.object({
  headline: freeTextSchema,
  badgeLabel: freeTextSchema,
  tone: z.enum(["primary", "neutral", "alert"]),
  metrics: z.array(freeTextSchema).default([]),
  counterargument: freeTextSchema,
  revisitTrigger: freeTextSchema,
});

const source = z.object({
  title: freeTextSchema,
  url: z
    .string()
    .nullable()
    .transform((value) => {
      const parsed = externalUrlSchema.safeParse(value);
      return parsed.success ? parsed.data : null;
    }),
  observedAt: wireTimestamp.nullable(),
});

const rawSection = z.object({
  status: z.enum(["ready", "empty", "failed", "refreshing"]),
  notices: z
    .array(z.enum(["krWarningsUnread", "usWarningsUnread"]))
    .default([]),
  asOf: wireTimestamp.nullable(),
  entries: z.array(
    z.object({
      symbol: chatIdSchema.nullable(),
      displayName: freeTextSchema.nullable().default(null),
      detail: z.enum(["available", "unavailable"]).default("unavailable"),
      body: freeTextSchema,
    }),
  ),
  sources: z.array(source).transform((sources) =>
    sources.flatMap((item, index) => {
      const number = parseEntityId(String(index + 1));
      const label = freeTextSchema.safeParse(`[${String(index + 1)}]`);
      return number.kind === "ok" && label.success
        ? [
            {
              ...item,
              number: number.value,
              label: label.data,
            },
          ]
        : [];
    }),
  ),
  comparisonRows: z.array(comparisonRow).default([]),
  layerCards: z.array(layerCard).default([]),
});

export type ResearchSource = Readonly<z.infer<typeof source>> & {
  readonly number: EntityId;
  readonly label: FreeText;
};

export type ResearchEntryView = {
  readonly symbol: EntityId | null;
  readonly displayName: FreeText | null;
  readonly detail: "available" | "unavailable";
  readonly body: FreeText;
};

export type ResearchSection = {
  readonly status: "ready" | "empty" | "failed" | "refreshing";
  readonly notices: readonly ("krWarningsUnread" | "usWarningsUnread")[];
  readonly asOf: z.infer<typeof wireTimestamp> | null;
  readonly entries: readonly ResearchEntryView[];
  readonly sources: readonly ResearchSource[];
  readonly comparisonRows?: readonly QuantComparisonRowView[];
  readonly layerCards?: readonly ResearchLayerCardView[];
};

const section = rawSection.transform((parsed): ResearchSection => ({
  status: parsed.status,
  notices: parsed.notices,
  asOf: parsed.asOf,
  entries: parsed.entries,
  sources: parsed.sources,
  ...(parsed.comparisonRows.length === 0
    ? {}
    : { comparisonRows: parsed.comparisonRows }),
  ...(parsed.layerCards.length === 0 ? {} : { layerCards: parsed.layerCards }),
}));

const dashboard = z.object({
  holdings: section,
  candidates: section,
  economy: section,
});

type Research = {
  readonly holdings: ResearchSection;
  readonly candidates: ResearchSection;
  readonly economy: ResearchSection;
};

export const getDashboardResearch = (): Promise<Result<Research, IpcFailure>> =>
  settleCall(commands.getDashboardResearch(), (result) =>
    settleWithSchema(wireOutcome(result), dashboard),
  );
