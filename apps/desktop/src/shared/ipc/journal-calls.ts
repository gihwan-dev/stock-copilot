import type { EntityId, InputValue, Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import {
  settleJournal,
  settleJournalRemoved,
  settleJournalWritten,
} from "./journal-schema";
import type {
  JournalClient,
  JournalRemovedView,
  JournalView,
  JournalWrittenView,
} from "./journal-views";
import { wireOutcome, type IpcFailure } from "./schema";

export const getJournal = (): Promise<Result<JournalView, IpcFailure>> =>
  settleCall(commands.getJournal({ scope: "recent" }), (outcome) =>
    settleJournal(wireOutcome(outcome)),
  );

const addJournalEntry = (
  text: InputValue,
): Promise<Result<JournalWrittenView, IpcFailure>> =>
  settleCall(commands.addJournalEntry({ text }), (outcome) =>
    settleJournalWritten(wireOutcome(outcome)),
  );

const deleteJournalEntry = (
  entryId: EntityId,
): Promise<Result<JournalRemovedView, IpcFailure>> =>
  settleCall(commands.deleteJournalEntry({ entry_id: entryId }), (outcome) =>
    settleJournalRemoved(wireOutcome(outcome)),
  );

export const journalClient: JournalClient = {
  load: getJournal,
  add: addJournalEntry,
  remove: deleteJournalEntry,
};
