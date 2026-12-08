import type { EntityId, FreeText, Timestamp } from "../lib";

type WeeklyFindingsStatus = "checked" | "unavailable";

export type WeeklyFindingKind =
  | "instrument-cap"
  | "instrument-warning"
  | "sector-cap"
  | "excluded-sector"
  | "excluded-type"
  | "excluded-non-common-share"
  | "sector-unassigned-holdings"
  | "minimum-cash"
  | "concentration-warning"
  | "concentration-unavailable"
  | "unresolved-principles"
  | "valuation-unavailable";

export type WeeklySecurityType =
  | "stock"
  | "foreign-stock"
  | "depositary-receipt"
  | "infrastructure-fund"
  | "reit"
  | "etf"
  | "foreign-etf"
  | "etn"
  | "stock-warrants";

export type WeeklyFindingView = {
  readonly id: EntityId;
  readonly kind: WeeklyFindingKind;
  readonly target: FreeText | null;
  readonly symbol: EntityId | null;
  readonly securityType: WeeklySecurityType | null;
  readonly count: FreeText | null;
};

type WeeklyScorecardStatus = "refreshed" | "failed";

export type WeeklyNarrativeStatus =
  "written" | "interrupted" | "unavailable" | "rejected";

export type WeeklyReviewCardView = {
  readonly week: FreeText;
  readonly findingsStatus: WeeklyFindingsStatus;
  readonly findings: readonly WeeklyFindingView[];
  readonly scorecard: WeeklyScorecardStatus;
  readonly narrativeStatus: WeeklyNarrativeStatus;
  readonly narrative: FreeText | null;
  readonly checkedAt?: Timestamp | undefined;
};

export type WeeklyReviewView =
  | { readonly status: "empty" }
  | { readonly status: "ready"; readonly card: WeeklyReviewCardView };
