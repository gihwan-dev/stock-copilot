import { z } from "zod";
import {
  externalUrlSchema,
  chatIdSchema,
  freeTextSchema,
  parseChartDecimal,
  parseEntityId,
  type ChartDecimal,
  type EntityId,
  type FreeText,
  type Result,
} from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import { settleWithSchema, wireOutcome, type IpcFailure } from "./schema";
import {
  comparisonRow,
  layerCard,
  type QuantComparisonRowView,
  type ResearchLayerCardView,
} from "./dashboard-research-rows";
import { wireTimestamp } from "./wire-values";

export type ResearchNoticeView =
  | "krWarningsUnread"
  | "usWarningsUnread"
  | "aiSummaryWithheld"
  | "partialAccountSync"
  | "aiSummaryUnavailable";

export type ResearchReasonView =
  | "noConnectorOrAccount"
  | "noHoldings"
  | "noQualifiedCandidates"
  | "notRunYet"
  | "accountSyncPending"
  | "accountSyncFailed"
  | "marketDataUnavailable"
  | "aiUnavailable"
  | "timedOut"
  | "storageUnavailable";

const researchNoticeSchema = z.enum([
  "krWarningsUnread",
  "usWarningsUnread",
  "aiSummaryWithheld",
  "partialAccountSync",
  "aiSummaryUnavailable",
]);

const researchReasonSchema = z.enum([
  "noConnectorOrAccount",
  "noHoldings",
  "noQualifiedCandidates",
  "notRunYet",
  "accountSyncPending",
  "accountSyncFailed",
  "marketDataUnavailable",
  "aiUnavailable",
  "timedOut",
  "storageUnavailable",
]);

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

const progressCount = z.unknown().transform((value, context): ChartDecimal => {
  const parsed = parseChartDecimal(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "progress" });
  return z.NEVER;
});

const progressSchema = z.strictObject({
  completed: progressCount,
  total: progressCount,
});

export type ResearchProgressView = {
  readonly completed: ChartDecimal;
  readonly total: ChartDecimal;
};

const rawSection = z.object({
  status: z.enum(["ready", "empty", "failed", "refreshing"]),
  reason: researchReasonSchema.nullable().optional().default(null),
  notices: z.array(researchNoticeSchema).default([]),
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
  progress: progressSchema.optional(),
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
  readonly reason?: ResearchReasonView;
  readonly notices: readonly ResearchNoticeView[];
  readonly asOf: z.infer<typeof wireTimestamp> | null;
  readonly entries: readonly ResearchEntryView[];
  readonly sources: readonly ResearchSource[];
  readonly comparisonRows?: readonly QuantComparisonRowView[];
  readonly layerCards?: readonly ResearchLayerCardView[];
  readonly progress?: ResearchProgressView;
};

const section = rawSection.transform((parsed): ResearchSection => ({
  status: parsed.status,
  ...(parsed.reason === null ? {} : { reason: parsed.reason }),
  notices: parsed.notices,
  asOf: parsed.asOf,
  entries: parsed.entries,
  sources: parsed.sources,
  ...(parsed.comparisonRows.length === 0
    ? {}
    : { comparisonRows: parsed.comparisonRows }),
  ...(parsed.layerCards.length === 0 ? {} : { layerCards: parsed.layerCards }),
  ...(parsed.progress === undefined ? {} : { progress: parsed.progress }),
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
