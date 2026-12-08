import { z } from "zod";
import { freeTextSchema, parseEntityId, type Result } from "../lib";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import { wireTimestamp } from "./wire-values";
import type {
  WeeklyReviewCardView,
  WeeklyReviewView,
} from "./weekly-review-views";

const findingKind = z.enum([
  "instrument-cap",
  "instrument-warning",
  "sector-cap",
  "excluded-sector",
  "excluded-type",
  "excluded-non-common-share",
  "sector-unassigned-holdings",
  "minimum-cash",
  "concentration-warning",
  "concentration-unavailable",
  "unresolved-principles",
  "valuation-unavailable",
]);

const securityType = z.enum([
  "stock",
  "foreign-stock",
  "depositary-receipt",
  "infrastructure-fund",
  "reit",
  "etf",
  "foreign-etf",
  "etn",
  "stock-warrants",
]);

const rawFinding = z.strictObject({
  kind: findingKind,
  target: freeTextSchema.nullable(),
  symbol: z.string().nullable(),
  security_type: securityType.nullable(),
  count: freeTextSchema.nullable(),
});

const cardSchema = z
  .strictObject({
    week: freeTextSchema,
    findings_status: z.enum(["checked", "unavailable"]),
    findings: z.array(rawFinding),
    scorecard: z.enum(["refreshed", "failed"]),
    narrative_status: z.enum([
      "written",
      "interrupted",
      "unavailable",
      "rejected",
    ]),
    narrative: freeTextSchema.nullable(),
    checked_at: wireTimestamp.optional(),
  })
  .transform((raw, context): WeeklyReviewCardView => {
    const findings = raw.findings.map((item, index) => {
      const id = parseEntityId(`${item.kind}-${String(index)}`);
      if (id.kind === "err") {
        context.addIssue({ code: "custom", message: "finding-id" });
        return z.NEVER;
      }
      const symbol = item.symbol === null ? null : parseEntityId(item.symbol);
      if (symbol !== null && symbol.kind === "err") {
        context.addIssue({ code: "custom", message: "finding-symbol" });
        return z.NEVER;
      }
      return {
        id: id.value,
        kind: item.kind,
        target: item.target,
        symbol: symbol === null ? null : symbol.value,
        securityType: item.security_type,
        count: item.count,
      };
    });
    return {
      week: raw.week,
      findingsStatus: raw.findings_status,
      findings,
      scorecard: raw.scorecard,
      narrativeStatus: raw.narrative_status,
      narrative: raw.narrative,
      ...(raw.checked_at === undefined ? {} : { checkedAt: raw.checked_at }),
    };
  });

const viewSchema = z
  .strictObject({
    status: z.enum(["empty", "ready"]),
    card: cardSchema.nullable(),
  })
  .transform((raw, context): WeeklyReviewView => {
    if (raw.status === "empty") return { status: "empty" };
    if (raw.card === null) {
      context.addIssue({ code: "custom", message: "missing-card" });
      return z.NEVER;
    }
    return { status: "ready", card: raw.card };
  });

export const settleWeeklyReview = (
  outcome: WireOutcome,
): Result<WeeklyReviewView, IpcFailure> =>
  settleWithSchema(outcome, viewSchema);
