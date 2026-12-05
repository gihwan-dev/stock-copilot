import type {
  EntityId,
  ExternalUrl,
  FreeText,
  Money,
  PercentDisplay,
  Timestamp,
} from "../lib";

type BriefingImportance = "warning" | "caution" | "reference";

type BriefingReason =
  | "rights-offering"
  | "capital-reduction"
  | "inquiry"
  | "trading-halt"
  | "administrative"
  | "material-correction"
  | "large-contribution"
  | "large-move"
  | "unconfirmed-move"
  | "ex-rights"
  | "conflicting-reports"
  | "notable-contribution"
  | "routine";

type BriefingFigureGap =
  | "no-daily-change"
  | "no-exchange-rate"
  | "no-valuation"
  | "stale-account"
  | "market-closed"
  | "session-unknown";

export type BriefingFigure =
  | {
      readonly kind: "known";
      readonly percent: PercentDisplay;
      readonly direction: "up" | "down" | "flat";
    }
  | { readonly kind: "missing"; readonly gap: BriefingFigureGap };

export type BriefingTotal =
  | {
      readonly kind: "known";
      readonly amount: Money;
      readonly direction: "up" | "down" | "flat";
    }
  | { readonly kind: "missing"; readonly gap: BriefingFigureGap };

type BriefingCauseKind =
  "disclosure" | "inquiry" | "ex-dividend" | "news" | "supply" | "market";

type BriefingCertainty = "confirmed" | "candidate";

type BriefingCauseView = {
  readonly kind: BriefingCauseKind;
  readonly certainty: BriefingCertainty;
  readonly text: FreeText;
  readonly cites: readonly EntityId[];
};

type BriefingConflictView = {
  readonly first: EntityId;
  readonly second: EntityId;
};

export type BriefingEntryView = {
  readonly symbol: EntityId;
  readonly name: FreeText;
  readonly importance: BriefingImportance;
  readonly reason: BriefingReason;
  readonly change: BriefingFigure;
  readonly contribution: BriefingFigure;
  readonly weight: BriefingFigure;
  readonly summary: FreeText;
  readonly market: "kr" | "us" | "other";
  readonly coverage: "collected" | "skipped";
  readonly evidenceCount: FreeText;
  readonly causes: readonly BriefingCauseView[];
  readonly conflicts: readonly BriefingConflictView[];
};

type BriefingMarketNote = {
  readonly text: FreeText;
  readonly cites: readonly EntityId[];
};

export type BriefingMarketFigures =
  | { readonly kind: "listed"; readonly lines: readonly FreeText[] }
  | { readonly kind: "unavailable" }
  | { readonly kind: "not-included" };

export type BriefingDigest = {
  readonly warningCount: FreeText;
  readonly cautionCount: FreeText;
  readonly referenceCount: FreeText;
  readonly total: BriefingTotal;
  readonly totalScope: "whole" | "partial";
  readonly entries: readonly BriefingEntryView[];
  readonly market: readonly BriefingMarketNote[];
  readonly marketFigures: BriefingMarketFigures;
  readonly account:
    | "ready"
    | "not-received"
    | "sync-failed"
    | "access-blocked"
    | "not-connected";
};

export type BriefingKind = "morning" | "closing-review" | "pre-us-market";

export type BriefingSourceKind = "web" | "news" | "disclosure";

export type BriefingFailure =
  "ai-unavailable" | "rate-limited" | "empty" | "rejected" | "format";

export type BriefingSourceView = {
  readonly id: EntityId;
  readonly title: FreeText;
  readonly url: ExternalUrl | undefined;
  readonly kind: BriefingSourceKind;
  readonly cite?: EntityId | undefined;
  readonly publisher?: FreeText | undefined;
  readonly observedAt?: Timestamp | undefined;
};

export type BriefingOutcome =
  | {
      readonly kind: "completed";
      readonly body: FreeText;
      readonly sources: readonly BriefingSourceView[];
    }
  | {
      readonly kind: "digest";
      readonly digest: BriefingDigest;
      readonly sources: readonly BriefingSourceView[];
    }
  | { readonly kind: "failed"; readonly reason: BriefingFailure };

export type BriefingSummary = {
  readonly id: EntityId;
  readonly kind: BriefingKind;
  readonly finishedAt: Timestamp;
  readonly outcome: BriefingOutcome;
};

export type BriefingsView = {
  readonly latest: BriefingSummary | undefined;
  readonly past: readonly BriefingSummary[];
};
