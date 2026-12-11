import type { EntityId, FreeText, InputValue, Result, Timestamp } from "../lib";
import type { IpcFailure } from "./schema";

export type JournalEntryView = {
  readonly id: EntityId;
  readonly text: FreeText;
  readonly writtenAt: Timestamp;
};

export type JournalDayView = {
  readonly id: EntityId;
  readonly date: Timestamp;
  readonly entries: readonly JournalEntryView[];
};

export type JournalView = {
  readonly asOf: Timestamp | undefined;
  readonly days: readonly JournalDayView[];
};

export type JournalWrittenView = {
  readonly date: Timestamp;
  readonly entry: JournalEntryView;
};

export type JournalClient = {
  readonly load: () => Promise<Result<JournalView, IpcFailure>>;
  readonly add: (
    text: InputValue,
  ) => Promise<Result<JournalWrittenView, IpcFailure>>;
};
