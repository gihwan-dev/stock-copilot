import { z } from "zod";
import {
  freeTextSchema,
  parseEntityId,
  parseFreeText,
  parseTicker,
  type FreeText,
  type Result,
  type Ticker,
} from "../lib";
import type { OrderHistoryRow, OrderHistoryView } from "./order-views";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import { wireMoney, wireQuantity, wireTimestamp } from "./wire-values";

const wireSymbol = z
  .unknown()
  .transform((value, context): Ticker | FreeText => {
    const ticker = parseTicker(value);
    if (ticker.kind === "ok") return ticker.value;
    const fallback = parseFreeText(value);
    if (fallback.kind === "ok") return fallback.value;
    context.addIssue({ code: "custom", message: "symbol" });
    return z.NEVER;
  });

const rowSchema = z
  .strictObject({
    id: z.string(),
    ordered_at: wireTimestamp,
    symbol: wireSymbol,
    name: freeTextSchema,
    side: z.enum(["buy", "sell"]),
    quantity: wireQuantity,
    filled_quantity: wireQuantity,
    price: z.union([wireMoney, z.null()]),
    filled_amount: z.union([wireMoney, z.null()]),
    status: z.enum([
      "pending",
      "partial-filled",
      "filled",
      "canceled",
      "rejected",
      "replaced",
      "unknown",
    ]),
    progress: z.enum(["unfilled", "partially-filled", "filled", "ended"]),
    filled_at: z.union([wireTimestamp, z.null()]),
  })
  .transform((raw, context): OrderHistoryRow => {
    const id = parseEntityId(raw.id);
    if (id.kind === "err") {
      context.addIssue({ code: "custom", message: "orderRow" });
      return z.NEVER;
    }
    return {
      id: id.value,
      orderedAt: raw.ordered_at,
      symbol: raw.symbol,
      name: raw.name,
      side: raw.side,
      quantity: raw.quantity,
      filledQuantity: raw.filled_quantity,
      price: raw.price ?? undefined,
      filledAmount: raw.filled_amount ?? undefined,
      status: raw.status,
      progress: raw.progress,
      filledAt: raw.filled_at ?? undefined,
    };
  });

const viewSchema = z
  .strictObject({
    recorded_at: wireTimestamp,
    rows: z.array(rowSchema),
    refresh: z.enum(["complete", "partial-failure"]),
  })
  .transform((raw): OrderHistoryView => ({
    recordedAt: raw.recorded_at,
    rows: raw.rows,
    refresh: raw.refresh,
  }));

const envelopeSchema = z
  .strictObject({
    recorded_at: wireTimestamp,
    rows: z.array(z.unknown()),
    order_history: viewSchema,
  })
  .transform((raw): OrderHistoryView => raw.order_history);

export const settleOrderHistory = (
  outcome: WireOutcome,
): Result<OrderHistoryView, IpcFailure> =>
  settleWithSchema(outcome, envelopeSchema);
