import type { EntityId, FreeText, Timestamp } from "../lib";
export type ThesisClaim = {
  readonly pendingSequence?: EntityId;
  readonly id: EntityId;
  readonly text: FreeText;
  readonly status: "confirmed" | "needs-review";
};

export type ThesisRevision = {
  readonly id: EntityId;
  readonly at: Timestamp | undefined;
  readonly summary: FreeText;
};

export type ThesisView = {
  readonly version: EntityId;
  readonly claims: readonly ThesisClaim[];
  readonly history: readonly ThesisRevision[];
};
