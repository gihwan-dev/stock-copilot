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
  JournalFolderOpenedView,
  JournalFolderView,
  JournalRemovedView,
  JournalReviewView,
  JournalSymbolView,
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

const symbolSchema = z
  .strictObject({
    symbol: entityId,
    market: z.enum(["KR", "US"]),
    name: noteText,
  })
  .transform((raw): JournalSymbolView => ({
    symbol: raw.symbol,
    market: raw.market,
    name: raw.name,
  }));

const reviewSchema = z
  .strictObject({
    id: entityId,
    text: noteText,
    written_at: wireTimestamp,
  })
  .transform((raw): JournalReviewView => ({
    id: raw.id,
    text: raw.text,
    writtenAt: raw.written_at,
  }));

const entrySchema = z
  .strictObject({
    id: entityId,
    text: noteText,
    written_at: wireTimestamp,
    symbols: z.array(symbolSchema),
    reviews: z.array(reviewSchema),
  })
  .transform((raw): JournalEntryView => ({
    id: raw.id,
    text: raw.text,
    writtenAt: raw.written_at,
    symbols: raw.symbols,
    reviews: raw.reviews,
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

const removedSchema = z
  .strictObject({
    entry_id: entityId,
    outcome: z.enum(["removed", "already-gone"]),
  })
  .transform((raw): JournalRemovedView => ({
    entryId: raw.entry_id,
    outcome: raw.outcome,
  }));

export const settleJournalRemoved = (
  outcome: WireOutcome,
): Result<JournalRemovedView, IpcFailure> =>
  settleWithSchema(outcome, removedSchema);

export const settleJournal = (
  outcome: WireOutcome,
): Result<JournalView, IpcFailure> => settleWithSchema(outcome, journalSchema);

export const settleJournalWritten = (
  outcome: WireOutcome,
): Result<JournalWrittenView, IpcFailure> =>
  settleWithSchema(outcome, writtenSchema);

const folderSchema = z
  .strictObject({ path: noteText })
  .transform((raw): JournalFolderView => ({ path: raw.path }));

const folderOpenedSchema = z
  .strictObject({ status: z.literal("opened") })
  .transform((raw): JournalFolderOpenedView => ({ status: raw.status }));

export const settleJournalFolder = (
  outcome: WireOutcome,
): Result<JournalFolderView, IpcFailure> =>
  settleWithSchema(outcome, folderSchema);

export const settleJournalFolderOpened = (
  outcome: WireOutcome,
): Result<JournalFolderOpenedView, IpcFailure> =>
  settleWithSchema(outcome, folderOpenedSchema);
