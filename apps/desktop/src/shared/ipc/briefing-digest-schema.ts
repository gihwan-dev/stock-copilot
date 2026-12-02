import { z } from "zod";
import { freeTextSchema, parseEntityId, type EntityId } from "../lib";
import type {
  BriefingDigest,
  BriefingFigure,
  BriefingMarketFigures,
  BriefingTotal,
} from "./briefing-views";
import { wireMoney, wirePercent } from "./wire-values";

const entityIdSchema = z.unknown().transform((value, context): EntityId => {
  const parsed = parseEntityId(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "id" });
  return z.NEVER;
});

const directionSchema = z.enum(["up", "down", "flat"]);

const gapSchema = z.enum([
  "no-daily-change",
  "no-exchange-rate",
  "no-valuation",
  "stale-account",
  "market-closed",
  "session-unknown",
]);

const figureSchema = z
  .union([
    z.strictObject({
      state: z.literal("known"),
      percent: wirePercent,
      direction: directionSchema,
    }),
    z.strictObject({
      state: gapSchema,
      percent: z.string(),
      direction: directionSchema,
    }),
  ])
  .transform((raw): BriefingFigure =>
    raw.state === "known"
      ? { kind: "known", percent: raw.percent, direction: raw.direction }
      : { kind: "missing", gap: raw.state },
  );

const totalSchema = z
  .union([
    z.strictObject({
      state: z.literal("known"),
      amount: wireMoney,
      direction: directionSchema,
    }),
    z.strictObject({
      state: gapSchema,
      amount: z.null().optional(),
      direction: directionSchema,
    }),
  ])
  .transform((raw): BriefingTotal =>
    raw.state === "known"
      ? { kind: "known", amount: raw.amount, direction: raw.direction }
      : { kind: "missing", gap: raw.state },
  );

const causeSchema = z.strictObject({
  kind: z.enum([
    "disclosure",
    "inquiry",
    "ex-dividend",
    "news",
    "supply",
    "market",
  ]),
  certainty: z.enum(["confirmed", "candidate"]),
  text: freeTextSchema,
  cites: z.array(entityIdSchema),
});

const entrySchema = z
  .strictObject({
    symbol: entityIdSchema,
    name: freeTextSchema,
    importance: z.enum(["warning", "caution", "reference"]),
    reason: z.enum([
      "rights-offering",
      "capital-reduction",
      "inquiry",
      "trading-halt",
      "administrative",
      "material-correction",
      "large-contribution",
      "large-move",
      "unconfirmed-move",
      "ex-rights",
      "conflicting-reports",
      "notable-contribution",
      "routine",
    ]),
    change: figureSchema,
    contribution: figureSchema,
    weight: figureSchema,
    summary: freeTextSchema,
    market: z.enum(["kr", "us", "other"]),
    coverage: z.enum(["collected", "skipped"]),
    evidence_count: freeTextSchema,
    causes: z.array(causeSchema),
    conflicts: z.array(
      z.strictObject({ first: entityIdSchema, second: entityIdSchema }),
    ),
  })
  .transform(({ evidence_count: evidenceCount, ...rest }) => ({
    ...rest,
    evidenceCount,
  }));

const marketFiguresSchema = z
  .strictObject({
    state: z.enum(["listed", "unavailable", "not-included"]),
    lines: z.array(freeTextSchema),
  })
  .transform((raw): BriefingMarketFigures =>
    raw.state === "listed"
      ? { kind: "listed", lines: raw.lines }
      : { kind: raw.state },
  );

export const digestSchema = z
  .strictObject({
    warning_count: freeTextSchema,
    caution_count: freeTextSchema,
    reference_count: freeTextSchema,
    total: totalSchema,
    total_scope: z.enum(["whole", "partial"]),
    entries: z.array(entrySchema),
    market: z.array(
      z.strictObject({ text: freeTextSchema, cites: z.array(entityIdSchema) }),
    ),
    market_figures: marketFiguresSchema,
    account: z.enum([
      "ready",
      "not-received",
      "sync-failed",
      "access-blocked",
      "not-connected",
    ]),
  })
  .transform((raw): BriefingDigest => ({
    warningCount: raw.warning_count,
    cautionCount: raw.caution_count,
    referenceCount: raw.reference_count,
    total: raw.total,
    totalScope: raw.total_scope,
    entries: raw.entries,
    market: raw.market,
    marketFigures: raw.market_figures,
    account: raw.account,
  }));
