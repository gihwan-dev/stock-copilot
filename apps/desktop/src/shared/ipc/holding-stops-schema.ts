import { z } from "zod";
import { chatIdSchema, type Result } from "../lib";
import { stopSchema } from "./instruments-schema";
import { wireTimestamp } from "./wire-values";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import type { HoldingStopReading, HoldingStopsView } from "./screen-sources";

const unavailableReasonSchema = z.enum(["delayed", "uncomputable"]);

type RawStopRow = {
  readonly status: "ready" | "no-entry" | "unavailable";
  readonly stop: z.infer<typeof stopSchema> | null;
  readonly stored_price_at: z.infer<typeof wireTimestamp> | null;
  readonly unavailable_reason?:
    z.infer<typeof unavailableReasonSchema> | undefined;
};

const unavailableReading = (
  raw: RawStopRow,
): HoldingStopReading | undefined => {
  if (raw.stop !== null || raw.stored_price_at !== null) return undefined;
  switch (raw.unavailable_reason) {
    case "delayed":
      return { kind: "delayed" };
    case "uncomputable":
      return { kind: "unavailable" };
    case undefined:
      return undefined;
  }
};

const readyReading = (raw: RawStopRow): HoldingStopReading | undefined =>
  raw.stop === null || raw.unavailable_reason !== undefined
    ? undefined
    : {
        kind: "ready",
        stop: raw.stop,
        storedAt: raw.stored_price_at ?? undefined,
      };

const noEntryReading = (raw: RawStopRow): HoldingStopReading | undefined =>
  raw.stop === null &&
  raw.stored_price_at === null &&
  raw.unavailable_reason === undefined
    ? { kind: "no-entry" }
    : undefined;

const toReading = (raw: RawStopRow): HoldingStopReading | undefined => {
  switch (raw.status) {
    case "ready":
      return readyReading(raw);
    case "no-entry":
      return noEntryReading(raw);
    case "unavailable":
      return unavailableReading(raw);
  }
};

const holdingStopRowSchema = z
  .strictObject({
    symbol: chatIdSchema,
    status: z.enum(["ready", "no-entry", "unavailable"]),
    stop: z.union([stopSchema, z.null()]),
    stored_price_at: z.union([wireTimestamp, z.null()]),
    unavailable_reason: unavailableReasonSchema.optional(),
  })
  .transform((raw, context) => {
    const reading = toReading(raw);
    if (reading === undefined) {
      context.addIssue({ code: "custom", message: "stop" });
      return z.NEVER;
    }
    return { id: raw.symbol, reading };
  });

const holdingStopsSchema = z
  .strictObject({
    rows: z.array(holdingStopRowSchema),
    checked_at: wireTimestamp.optional(),
  })
  .transform((raw): HoldingStopsView => ({
    rows: raw.rows,
    ...(raw.checked_at === undefined ? {} : { checkedAt: raw.checked_at }),
  }));

export const settleHoldingStops = (
  outcome: WireOutcome,
): Result<HoldingStopsView, IpcFailure> =>
  settleWithSchema(outcome, holdingStopsSchema);
