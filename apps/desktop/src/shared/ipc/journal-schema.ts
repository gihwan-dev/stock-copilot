import { z } from "zod";
import {
  parseEntityId,
  parseFreeText,
  type EntityId,
  type FreeText,
  type Result,
} from "../lib";
import type {
  JournalDayView,
  JournalEntryView,
  JournalView,
  JournalWrittenView,
} from "./journal-views";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import { wireTimestamp } from "./wire-values";

const entityId = z.unknown().transform((value, context): EntityId => {
  const parsed = parseEntityId(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "id" });
  return z.NEVER;
});

const noteText = z
  .string()
  .min(1)
  .transform((value, context): FreeText => {
    const parsed = parseFreeText(value);
    if (parsed.kind === "ok") return parsed.value;
    context.addIssue({ code: "custom", message: "text" });
    return z.NEVER;
  });

const entrySchema = z
  .strictObject({
    id: entityId,
    text: noteText,
    written_at: wireTimestamp,
  })
  .transform((raw): JournalEntryView => ({
    id: raw.id,
    text: raw.text,
    writtenAt: raw.written_at,
  }));

const daySchema = z
  .strictObject({
    date: wireTimestamp,
    entries: z.array(entrySchema).min(1),
  })
  .transform((raw, context): JournalDayView => {
    const id = parseEntityId(raw.date);
    if (id.kind === "err") {
      context.addIssue({ code: "custom", message: "day" });
      return z.NEVER;
    }
    return { id: id.value, date: raw.date, entries: raw.entries };
  });

const journalSchema = z
  .strictObject({
    as_of: z.union([wireTimestamp, z.null()]),
    days: z.array(daySchema),
  })
  .transform((raw): JournalView => ({
    asOf: raw.as_of ?? undefined,
    days: raw.days,
  }));

const writtenSchema = z
  .strictObject({
    date: wireTimestamp,
    entry: entrySchema,
  })
  .transform((raw): JournalWrittenView => ({
    date: raw.date,
    entry: raw.entry,
  }));

export const settleJournal = (
  outcome: WireOutcome,
): Result<JournalView, IpcFailure> => settleWithSchema(outcome, journalSchema);

export const settleJournalWritten = (
  outcome: WireOutcome,
): Result<JournalWrittenView, IpcFailure> =>
  settleWithSchema(outcome, writtenSchema);
