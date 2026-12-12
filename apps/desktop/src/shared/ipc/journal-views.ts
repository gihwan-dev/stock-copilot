import type { EntityId, FreeText, InputValue, Result, Timestamp } from "../lib";
import type { IpcFailure } from "./schema";

export type JournalSymbolView = {
  readonly symbol: EntityId;
  readonly market: "KR" | "US";
  readonly name: FreeText;
};

export type JournalReviewView = {
  readonly id: EntityId;
  readonly text: FreeText;
  readonly writtenAt: Timestamp;
};

export type JournalEntryView = {
  readonly id: EntityId;
  readonly text: FreeText;
  readonly writtenAt: Timestamp;
  readonly symbols: readonly JournalSymbolView[];
  readonly reviews: readonly JournalReviewView[];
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

export type JournalRemovedView = {
  readonly entryId: EntityId;
  readonly outcome: "removed" | "already-gone";
};

export type JournalFolderView = {
  readonly path: FreeText;
};

export type JournalFolderOpenedView = {
  readonly status: "opened";
};

export type JournalClient = {
  readonly load: () => Promise<Result<JournalView, IpcFailure>>;
  readonly add: (
    text: InputValue,
  ) => Promise<Result<JournalWrittenView, IpcFailure>>;
  readonly remove: (
    entryId: EntityId,
  ) => Promise<Result<JournalRemovedView, IpcFailure>>;
  readonly folder: () => Promise<Result<JournalFolderView, IpcFailure>>;
  readonly openFolder: () => Promise<
    Result<JournalFolderOpenedView, IpcFailure>
  >;
};
