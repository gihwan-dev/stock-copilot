import { z } from "zod";
import {
  externalUrlSchema,
  freeTextSchema,
  parseEntityId,
  type EntityId,
  type Result,
} from "../lib";
import type {
  ImportantDisclosureLine,
  ImportantDisclosuresView,
} from "./disclosure-views";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import { wireTimestamp } from "./wire-values";

const entityId = z.unknown().transform((value, context): EntityId => {
  const parsed = parseEntityId(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "entity" });
  return z.NEVER;
});

const disclosureLinkSchema = z.union([
  externalUrlSchema,
  z.unknown().transform((): undefined => undefined),
]);

const cardSchema = z
  .strictObject({
    url: disclosureLinkSchema,
    symbol: entityId,
    name: freeTextSchema,
    title: freeTextSchema,
    level: z.enum(["urgent", "high"]),
    recorded_at: wireTimestamp,
  })
  .transform((raw, context): ImportantDisclosureLine => {
    const id = parseEntityId(
      raw.url ?? `${raw.symbol}|${raw.recorded_at}|${raw.title}`,
    );
    if (id.kind === "err") {
      context.addIssue({ code: "custom", message: "disclosure" });
      return z.NEVER;
    }
    return {
      id: id.value,
      url: raw.url,
      symbol: raw.symbol,
      name: raw.name,
      title: raw.title,
      level: raw.level,
      recordedAt: raw.recorded_at,
    };
  });

const viewSchema = z
  .strictObject({ cards: z.array(cardSchema) })
  .transform((raw): ImportantDisclosuresView => ({ cards: raw.cards }));

export const settleImportantDisclosures = (
  outcome: WireOutcome,
): Result<ImportantDisclosuresView, IpcFailure> =>
  settleWithSchema(outcome, viewSchema);
