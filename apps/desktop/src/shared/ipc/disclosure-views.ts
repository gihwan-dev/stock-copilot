import type { EntityId, ExternalUrl, FreeText, Timestamp } from "../lib";

type DisclosureLevel = "urgent" | "high";

export type ImportantDisclosureLine = {
  readonly id: EntityId;
  readonly url: ExternalUrl | undefined;
  readonly symbol: EntityId;
  readonly name: FreeText;
  readonly title: FreeText;
  readonly level: DisclosureLevel;
  readonly recordedAt: Timestamp;
};

export type ImportantDisclosuresView = {
  readonly cards: readonly ImportantDisclosureLine[];
  readonly checkedAt?: Timestamp | undefined;
};
