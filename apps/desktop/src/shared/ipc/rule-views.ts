import type {
  ChartDecimal,
  EntityId,
  FreeText,
  PercentDisplay,
  Timestamp,
} from "../lib";

type RuleIntervalView = {
  readonly low: PercentDisplay;
  readonly high: PercentDisplay;
};

export type RuleSummaryView =
  | { readonly readiness: "too-few" }
  | {
      readonly readiness: "ready";
      readonly stock: PercentDisplay;
      readonly benchmark: PercentDisplay;
      readonly excess: PercentDisplay;
      readonly mae: PercentDisplay;
      readonly interval: RuleIntervalView | undefined;
    };

export type RuleResponseView = {
  readonly id: EntityId;
  readonly group: "executed" | "skipped" | "unanswered";
  readonly resolved: ChartDecimal;
  readonly summary: RuleSummaryView;
};

export type RuleHorizonView = {
  readonly id: EntityId;
  readonly horizon: "5" | "20" | "60";
  readonly resolved: ChartDecimal;
  readonly pending: ChartDecimal;
  readonly unavailable: ChartDecimal;
  readonly summary: RuleSummaryView;
  readonly responses: readonly RuleResponseView[];
};

export type RuleScoreView = {
  readonly id: EntityId;
  readonly direction: "buy" | "sell";
  readonly signals: ChartDecimal;
  readonly horizons: readonly RuleHorizonView[];
};

export type RuleSignalExportSummaryView = {
  readonly exportedCount: ChartDecimal;
  readonly savedPath: FreeText;
  readonly exportedAt: Timestamp;
};

export type RuleScorecardView = {
  readonly status: "empty" | "ready";
  readonly version: "current-only" | "older-excluded";
  readonly older: ChartDecimal;
  readonly minimum: ChartDecimal;
  readonly rules: readonly RuleScoreView[];
  readonly asOf?: Timestamp | undefined;
  readonly exportSummary?: RuleSignalExportSummaryView | undefined;
};

export type RuleParts = {
  readonly score: RuleScoreView;
  readonly horizon: RuleHorizonView;
  readonly response: RuleResponseView;
  readonly summary: RuleSummaryView;
};
