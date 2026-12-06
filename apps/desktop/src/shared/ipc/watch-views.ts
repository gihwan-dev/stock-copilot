import type { ChartDecimal, EntityId, FreeText, Money, Ticker } from "../lib";

export type BuyConditionKind =
  | "close_above_long_average"
  | "short_average_above_long"
  | "near_year_high"
  | "index_outperformance"
  | "squeeze_breakout"
  | "no_risk_disclosure";

export type SignalWatchStateView =
  | "signal_active"
  | "near_threshold"
  | "watch_neutral"
  | "market_closed_standby";

export type SampleReadinessView = "cold" | "warming" | "mature";

type ProbabilityCapFlagView = "within_scale" | "capped_seventy";

export type SignalWatchCardView = {
  readonly id: EntityId;
  readonly name: FreeText;
  readonly ticker: Ticker;
  readonly origin: "holding" | "watchlist";
  readonly direction: "buy" | "sell";
  readonly watchState: SignalWatchStateView;
  readonly market: "open" | "closed";
  readonly price: Money | undefined;
  readonly priceLabel: FreeText | undefined;
  readonly metConditions: readonly BuyConditionKind[];
  readonly metCount: ChartDecimal;
  readonly shortfallPct: FreeText | undefined;
  readonly stopLine: Money | undefined;
  readonly stopLineLabel: FreeText | undefined;
  readonly stopMarginPct: FreeText | undefined;
  readonly cappedProbability: FreeText | undefined;
  readonly capFlag: ProbabilityCapFlagView;
  readonly deltaVsBasePp: FreeText | undefined;
  readonly naturalHitsPerHundred: ChartDecimal | undefined;
  readonly naturalHitsLabel: FreeText | undefined;
  readonly sampleReadiness: SampleReadinessView;
  readonly headlineSummary: FreeText;
  readonly counterargumentFirst: FreeText;
};
