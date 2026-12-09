import { z } from "zod";
import {
  err,
  ok,
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
  type ChartDecimal,
  type FreeText,
  type Result,
} from "../lib";
import type {
  RuleHorizonView,
  RuleResponseView,
  RuleScoreView,
  RuleScorecardView,
  RuleSignalExportSummaryView,
  RuleSummaryView,
} from "./rule-views";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import { wirePercent, wireTimestamp } from "./wire-values";

const count = z.unknown().transform((value, context): ChartDecimal => {
  const parsed = parseChartDecimal(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "count" });
  return z.NEVER;
});

const savedPath = z.unknown().transform((value, context): FreeText => {
  const parsed = parseFreeText(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "saved-path" });
  return z.NEVER;
});

const exportSummarySchema = z
  .strictObject({
    exported_count: count,
    saved_path: savedPath,
    exported_at: wireTimestamp,
  })
  .transform((raw): RuleSignalExportSummaryView => ({
    exportedCount: raw.exported_count,
    savedPath: raw.saved_path,
    exportedAt: raw.exported_at,
  }));

const summarySchema = z
  .strictObject({
    readiness: z.enum(["too-few", "ready"]),
    stock: z.union([wirePercent, z.null()]),
    benchmark: z.union([wirePercent, z.null()]),
    excess: z.union([wirePercent, z.null()]),
    mae: z.union([wirePercent, z.null()]),
    interval: z.union([
      z.strictObject({ low: wirePercent, high: wirePercent }),
      z.null(),
    ]),
  })
  .transform((raw, context): RuleSummaryView => {
    if (raw.readiness === "too-few") return { readiness: "too-few" };
    if (
      raw.stock === null ||
      raw.benchmark === null ||
      raw.excess === null ||
      raw.mae === null
    ) {
      context.addIssue({ code: "custom", message: "summary" });
      return z.NEVER;
    }
    return {
      readiness: "ready",
      stock: raw.stock,
      benchmark: raw.benchmark,
      excess: raw.excess,
      mae: raw.mae,
      interval: raw.interval ?? undefined,
    };
  });

const responseSchema = z.strictObject({
  group: z.enum(["executed", "skipped", "unanswered"]),
  resolved: count,
  summary: summarySchema,
});

const horizonSchema = z.strictObject({
  horizon: z.enum(["5", "20", "60"]),
  resolved: count,
  pending: count,
  unavailable: count,
  summary: summarySchema,
  responses: z.array(responseSchema),
});

const ruleSchema = z.strictObject({
  direction: z.enum(["buy", "sell"]),
  signals: count,
  horizons: z.array(horizonSchema),
});

type RawRule = Readonly<z.infer<typeof ruleSchema>>;
type RawHorizon = Readonly<z.infer<typeof horizonSchema>>;
type RawResponse = Readonly<z.infer<typeof responseSchema>>;

const toResponse = (
  rule: RawRule,
  horizon: RawHorizon,
  raw: RawResponse,
): readonly RuleResponseView[] => {
  const id = parseEntityId(`${rule.direction}:${horizon.horizon}:${raw.group}`);
  return id.kind === "ok"
    ? [
        {
          id: id.value,
          group: raw.group,
          resolved: raw.resolved,
          summary: raw.summary,
        },
      ]
    : [];
};

const toHorizon = (
  rule: RawRule,
  raw: RawHorizon,
): readonly RuleHorizonView[] => {
  const id = parseEntityId(`${rule.direction}:${raw.horizon}`);
  return id.kind === "ok"
    ? [
        {
          id: id.value,
          horizon: raw.horizon,
          resolved: raw.resolved,
          pending: raw.pending,
          unavailable: raw.unavailable,
          summary: raw.summary,
          responses: raw.responses.flatMap((item) =>
            toResponse(rule, raw, item),
          ),
        },
      ]
    : [];
};

const toRule = (raw: RawRule): readonly RuleScoreView[] => {
  const id = parseEntityId(raw.direction);
  return id.kind === "ok"
    ? [
        {
          id: id.value,
          direction: raw.direction,
          signals: raw.signals,
          horizons: raw.horizons.flatMap((item) => toHorizon(raw, item)),
        },
      ]
    : [];
};

const viewSchema = z
  .strictObject({
    status: z.enum(["empty", "ready"]),
    version: z.enum(["current-only", "older-excluded"]),
    older: count,
    minimum: count,
    rules: z.array(ruleSchema),
    as_of: wireTimestamp.optional(),
    export_summary: exportSummarySchema.optional(),
  })
  .transform((raw): RuleScorecardView => ({
    status: raw.status,
    version: raw.version,
    older: raw.older,
    minimum: raw.minimum,
    rules: raw.rules.flatMap(toRule),
    ...(raw.as_of === undefined ? {} : { asOf: raw.as_of }),
    ...(raw.export_summary === undefined
      ? {}
      : { exportSummary: raw.export_summary }),
  }));

export const settleRuleScorecard = (
  outcome: WireOutcome,
): Result<RuleScorecardView, IpcFailure> =>
  settleWithSchema(outcome, viewSchema);

export const settleRuleSignalExport = (
  outcome: WireOutcome,
): Result<RuleSignalExportSummaryView, IpcFailure> => {
  const settled = settleWithSchema(outcome, viewSchema);
  if (settled.kind === "err") return settled;
  if (settled.value.exportSummary === undefined)
    return err({ kind: "command", error: { kind: "bug" } });
  return ok(settled.value.exportSummary);
};
