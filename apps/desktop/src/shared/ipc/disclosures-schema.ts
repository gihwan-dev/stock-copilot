import { z } from "zod";
import {
  externalUrlSchema,
  freeTextSchema,
  parseEntityId,
  type EntityId,
  type ExternalUrl,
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

const rawCardSchema = z.strictObject({
  url: z.unknown(),
  symbol: entityId,
  name: freeTextSchema,
  title: freeTextSchema,
  level: z.enum(["urgent", "high"]),
  recorded_at: wireTimestamp,
});

const viewSchema = z
  .strictObject({
    cards: z.array(rawCardSchema),
    checked_at: wireTimestamp.optional(),
  })
  .transform((raw, context): ImportantDisclosuresView => {
    const cards = raw.cards.flatMap(
      (entry, index): readonly ImportantDisclosureLine[] => {
        const parsedLink = externalUrlSchema.safeParse(entry.url);
        const url: ExternalUrl | undefined = parsedLink.success
          ? parsedLink.data
          : undefined;
        const rawUrl = typeof entry.url === "string" ? entry.url : "";
        const fallback = `${entry.symbol}|${entry.recorded_at}|${entry.title}|${rawUrl}|${String(index)}`;
        const id = parseEntityId(url ?? fallback);
        if (id.kind === "err") {
          context.addIssue({ code: "custom", message: "disclosure" });
          return [];
        }
        return [
          {
            id: id.value,
            url,
            symbol: entry.symbol,
            name: entry.name,
            title: entry.title,
            level: entry.level,
            recordedAt: entry.recorded_at,
          },
        ];
      },
    );
    return {
      cards,
      ...(raw.checked_at === undefined ? {} : { checkedAt: raw.checked_at }),
    };
  });

export const settleImportantDisclosures = (
  outcome: WireOutcome,
): Result<ImportantDisclosuresView, IpcFailure> =>
  settleWithSchema(outcome, viewSchema);
