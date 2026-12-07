import { z } from "zod";
import { chatIdSchema, type Result } from "../lib";
import { stopSchema } from "./instruments-schema";
import { wireTimestamp } from "./wire-values";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import type { HoldingStopReading, HoldingStopsView } from "./screen-sources";

const holdingStopRowSchema = z
  .strictObject({
    symbol: chatIdSchema,
    status: z.enum(["ready", "no-entry", "unavailable"]),
    stop: z.union([stopSchema, z.null()]),
    stored_price_at: z.union([wireTimestamp, z.null()]),
  })
  .transform((raw, context) => {
    const reading = ((): HoldingStopReading | undefined => {
      switch (raw.status) {
        case "ready":
          return raw.stop === null
            ? undefined
            : {
                kind: "ready",
                stop: raw.stop,
                storedAt: raw.stored_price_at ?? undefined,
              };
        case "no-entry":
        case "unavailable":
          return raw.stop === null && raw.stored_price_at === null
            ? { kind: raw.status }
            : undefined;
      }
    })();
    if (reading === undefined) {
      context.addIssue({ code: "custom", message: "stop" });
      return z.NEVER;
    }
    return { id: raw.symbol, reading };
  });

const holdingStopsSchema = z
  .strictObject({ rows: z.array(holdingStopRowSchema) })
  .transform((raw): HoldingStopsView => ({ rows: raw.rows }));

export const settleHoldingStops = (
  outcome: WireOutcome,
): Result<HoldingStopsView, IpcFailure> =>
  settleWithSchema(outcome, holdingStopsSchema);
