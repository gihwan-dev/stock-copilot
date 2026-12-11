import type { InputValue, Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import { settleJournal, settleJournalWritten } from "./journal-schema";
import type {
  JournalClient,
  JournalView,
  JournalWrittenView,
} from "./journal-views";
import { wireOutcome, type IpcFailure } from "./schema";

export const getJournal = (): Promise<Result<JournalView, IpcFailure>> =>
  settleCall(commands.getJournal({ scope: "recent" }), (outcome) =>
    settleJournal(wireOutcome(outcome)),
  );

export const addJournalEntry = (
  text: InputValue,
): Promise<Result<JournalWrittenView, IpcFailure>> =>
  settleCall(commands.addJournalEntry({ text }), (outcome) =>
    settleJournalWritten(wireOutcome(outcome)),
  );

export const journalClient: JournalClient = {
  load: getJournal,
  add: addJournalEntry,
};
