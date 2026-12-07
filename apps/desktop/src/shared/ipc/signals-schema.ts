import { z } from "zod";
import {
  freeTextSchema,
  parseEntityId,
  type EntityId,
  type Result,
} from "../lib";
import type {
  OrderRequestOutcome,
  SignalBasisView,
  SignalCardView,
  SignalSource,
  SignalsView,
} from "./estimate-views";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import {
  buyConditionEnum,
  watchCardSchema,
  watchDecimal,
  watchSymbolSchema,
} from "./watch-schema";
import { wireMoney, wirePercent, wireQuantity } from "./wire-values";

const proposalSchema = z.unknown().transform((value, context): EntityId => {
  const id = parseEntityId(value);
  if (id.kind === "ok") return id.value;
  context.addIssue({ code: "custom", message: "proposal" });
  return z.NEVER;
});

const sourceSchema = z.strictObject({
  kind: z.enum(["tool", "web", "news", "disclosure"]),
  label: freeTextSchema,
});

const basisSchema = z
  .strictObject({
    kind: z.enum(["probability", "conditions", "trailing_stop"]),
    conditions: z.array(buyConditionEnum),
    stop_line: z.union([wireMoney, z.null()]),
  })
  .transform((raw, context): SignalBasisView => {
    switch (raw.kind) {
      case "probability":
        return { kind: "probability" };
      case "conditions":
        return { kind: "conditions", conditions: raw.conditions };
      case "trailing_stop":
        if (raw.stop_line === null) {
          context.addIssue({ code: "custom", message: "stop_line" });
          return z.NEVER;
        }
        return { kind: "trailing-stop", line: raw.stop_line };
    }
  });

const sizedSchema = z
  .strictObject({
    status: z.literal("sized"),
    reason: z.null(),
    quantity: wireQuantity,
    amount: wireMoney,
    amount_basis: z.enum(["fixed", "estimated"]),
    costs: z.union([wireMoney, z.null()]),
    weight_after: z.union([wirePercent, z.null()]),
    weight_gap: z.union([
      z.enum([
        "insufficient-cash",
        "sell-exceeds-holding",
        "account-unreadable",
        "not-computable",
      ]),
      z.null(),
    ]),
  })
  .refine((raw) => (raw.weight_after === null) !== (raw.weight_gap === null))
  .transform((raw): SignalCardView["sizing"] => ({
    kind: "sized",
    quantity: raw.quantity,
    amount: raw.amount,
    amountBasis: raw.amount_basis,
    costs: raw.costs ?? undefined,
    weightAfter: raw.weight_after ?? undefined,
    weightGap: raw.weight_gap ?? undefined,
  }));

const unavailableSchema = z
  .strictObject({
    status: z.literal("unavailable"),
    reason: z.enum([
      "no-proposal",
      "unreadable",
      "price-unknown",
      "not-computable",
    ]),
    quantity: z.null(),
    amount: z.null(),
    amount_basis: z.null(),
    costs: z.null(),
    weight_after: z.null(),
    weight_gap: z.null(),
  })
  .transform((raw): SignalCardView["sizing"] => ({
    kind: "unavailable",
    reason: raw.reason,
  }));

const sizingSchema = z.union([sizedSchema, unavailableSchema]);

const cardSchema = z
  .strictObject({
    symbol: watchSymbolSchema,
    name: freeTextSchema,
    direction: z.enum(["buy", "sell"]),
    market: z.enum(["open", "closed"]),
    order_switch: z.enum(["on", "off"]),
    price: z.union([wireMoney, z.null()]),
    ai_probability: wirePercent,
    tracked_probability: wirePercent,
    threshold: wirePercent,
    bin_hit_rate: z.union([wirePercent, z.null()]),
    bin_count: watchDecimal,
    rationale: freeTextSchema,
    counterargument: freeTextSchema,
    sources: z.array(sourceSchema),
    proposal: z.union([proposalSchema, z.null()]),
    basis: basisSchema.optional(),
    sizing: sizingSchema.optional(),
    snapshot: proposalSchema.optional(),
  })
  .transform((raw, context): SignalCardView => {
    const cited = raw.sources.flatMap(
      (source, index): readonly SignalSource[] => {
        const id = parseEntityId(`${raw.symbol.id}:${String(index)}`);
        return id.kind === "ok"
          ? [{ id: id.value, kind: source.kind, label: source.label }]
          : [];
      },
    );
    if (cited.length !== raw.sources.length) {
      context.addIssue({ code: "custom", message: "source" });
      return z.NEVER;
    }
    return {
      id: raw.symbol.id,
      name: raw.name,
      ticker: raw.symbol.ticker,
      direction: raw.direction,
      market: raw.market,
      orderSwitch: raw.order_switch,
      proposal: raw.proposal ?? undefined,
      price: raw.price ?? undefined,
      sizing: raw.sizing ?? { kind: "pending" },
      aiProbability: raw.ai_probability,
      trackedProbability: raw.tracked_probability,
      threshold: raw.threshold,
      binHitRate: raw.bin_hit_rate ?? undefined,
      binCount: raw.bin_count,
      rationale: raw.rationale,
      counterargument: raw.counterargument,
      sources: cited,
      ...(raw.basis === undefined ? {} : { basis: raw.basis }),
      ...(raw.snapshot === undefined ? {} : { snapshot: raw.snapshot }),
    };
  });

const viewSchema = z
  .strictObject({
    cards: z.array(cardSchema),
    watchCards: z.array(watchCardSchema).optional(),
  })
  .transform((raw): SignalsView => ({
    cards: raw.cards,
    ...(raw.watchCards === undefined || raw.watchCards.length === 0
      ? {}
      : { watchCards: raw.watchCards }),
  }));

const rejectionReasons = {
  none: "other",
  "presence-denied": "presence-denied",
  "switch-off": "switch-off",
  "hourly-limit": "hourly-limit",
  "dialog-in-progress": "dialog-in-progress",
  cooldown: "cooldown",
  "already-consumed": "already-consumed",
  "proposal-unavailable": "proposal-unavailable",
  "market-closed": "market-closed",
  "conditions-changed": "conditions-changed",
  "high-value-rejected": "high-value-rejected",
  other: "other",
} as const;

const approvalSchema = z
  .strictObject({
    status: z.enum([
      "submitted",
      "rejected",
      "broker-rejected",
      "outcome-unknown",
      "unavailable",
    ]),
    reason: z.enum([
      "none",
      "presence-denied",
      "switch-off",
      "hourly-limit",
      "dialog-in-progress",
      "cooldown",
      "already-consumed",
      "proposal-unavailable",
      "market-closed",
      "conditions-changed",
      "high-value-rejected",
      "other",
    ]),
  })
  .transform((raw): OrderRequestOutcome => {
    switch (raw.status) {
      case "submitted":
        return "requested";
      case "outcome-unknown":
        return "outcome-unknown";
      case "unavailable":
        return "unavailable";
      case "broker-rejected":
        return raw.reason === "high-value-rejected"
          ? "high-value-rejected"
          : "broker-rejected";
      case "rejected":
        return rejectionReasons[raw.reason];
    }
  });

const skipSchema = z
  .strictObject({ outcome: z.literal("recorded") })
  .transform((): "recorded" => "recorded");

export const settleSignals = (
  outcome: WireOutcome,
): Result<SignalsView, IpcFailure> => settleWithSchema(outcome, viewSchema);

export const settleSkip = (
  outcome: WireOutcome,
): Result<"recorded", IpcFailure> => settleWithSchema(outcome, skipSchema);

export const settleApproval = (
  outcome: WireOutcome,
): Result<OrderRequestOutcome, IpcFailure> =>
  settleWithSchema(outcome, approvalSchema);
