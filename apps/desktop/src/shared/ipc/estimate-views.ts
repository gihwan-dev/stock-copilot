import type {
  ChartDecimal,
  EntityId,
  ExternalUrl,
  FreeText,
  InputValue,
  Money,
  PercentDisplay,
  Quantity,
  Result,
  Ticker,
  Timestamp,
} from "../lib";
import type { BriefingsView } from "./briefing-views";
import type { RuleScorecardView } from "./rule-views";
import type { SignalSizingGap, SignalWeightGap } from "./signal-sizing-views";
import type { IpcFailure } from "./schema";
import type { BuyConditionKind, SignalWatchCardView } from "./watch-views";

export type {
  BriefingEntryView,
  BriefingFailure,
  BriefingKind,
  BriefingOutcome,
  BriefingSourceKind,
  BriefingSourceView,
  BriefingSummary,
  BriefingsView,
} from "./briefing-views";
export type {
  SampleReadinessView,
  SignalWatchCardView,
  SignalWatchStateView,
} from "./watch-views";

export type SignalSourceKind = "tool" | "web" | "news" | "disclosure";

export type SignalSource = {
  readonly id: EntityId;
  readonly kind: SignalSourceKind;
  readonly label: FreeText;
};

type SignalSizing =
  | {
      readonly kind: "sized";
      readonly quantity: Quantity;
      readonly amount: Money;
      readonly amountBasis: "exact" | "estimated";
      readonly costs: Money | undefined;
      readonly weightAfter: PercentDisplay | undefined;
      readonly weightGap: SignalWeightGap | undefined;
    }
  | { readonly kind: "zero"; readonly reason: FreeText }
  | { readonly kind: "unavailable"; readonly reason: SignalSizingGap }
  | { readonly kind: "pending" };

export type SignalBasisView =
  | { readonly kind: "probability" }
  | {
      readonly kind: "conditions";
      readonly conditions: readonly BuyConditionKind[];
    }
  | { readonly kind: "trailing-stop"; readonly line: Money };

export type SignalCardView = {
  readonly id: EntityId;
  readonly name: FreeText;
  readonly ticker: Ticker;
  readonly direction: "buy" | "sell";
  readonly market: "open" | "closed";
  readonly orderSwitch: "on" | "off";
  readonly unknownProposal?: EntityId | null;
  readonly proposal: EntityId | undefined;
  readonly price: Money | undefined;
  readonly sizing: SignalSizing;
  readonly aiProbability: PercentDisplay;
  readonly trackedProbability: PercentDisplay;
  readonly threshold: PercentDisplay;
  readonly binHitRate: PercentDisplay | undefined;
  readonly binCount: ChartDecimal;
  readonly rationale: FreeText;
  readonly counterargument: FreeText;
  readonly sources: readonly SignalSource[];
  readonly basis?: SignalBasisView;
  readonly snapshot?: EntityId;
};

export type SignalsView = {
  readonly cards: readonly SignalCardView[];
  readonly watchCards?: readonly SignalWatchCardView[];
  readonly evaluatedAt?: Timestamp | undefined;
};

export type ScorecardBinRow = {
  readonly id: EntityId;
  readonly label: FreeText;
  readonly meanPrediction: ChartDecimal;
  readonly hitRate: ChartDecimal;
  readonly count: ChartDecimal;
};

export type ScorecardCombination = {
  readonly id: EntityId;
  readonly model: FreeText;
  readonly horizon: FreeText;
  readonly judged: ChartDecimal;
  readonly verdict: "pending" | "ready";
  readonly brier: ChartDecimal | undefined;
  readonly bins: readonly ScorecardBinRow[];
  readonly signalReturn: PercentDisplay | undefined;
  readonly benchmarkReturn: PercentDisplay | undefined;
  readonly intervalLow: PercentDisplay | undefined;
  readonly intervalHigh: PercentDisplay | undefined;
  readonly intervalEdge?: "positive" | "negative" | "unconfirmed" | undefined;
  readonly comparisons: ChartDecimal;
};

export type ScorecardScreenView = {
  readonly combinations: readonly ScorecardCombination[];
  readonly asOf?: Timestamp | undefined;
};

export type InstrumentListRow = {
  readonly id: EntityId;
  readonly name: FreeText;
  readonly ticker: Ticker;
  readonly origin: "holding" | "watchlist";
  readonly todayRate: PercentDisplay | undefined;
  readonly direction: "up" | "down" | "flat";
  readonly quotedAt?: Timestamp | undefined;
};

export type InstrumentListView = {
  readonly rows: readonly InstrumentListRow[];
  readonly asOf?: Timestamp | undefined;
};

export type InstrumentCandle = {
  readonly id: EntityId;
  readonly label: FreeText;
  readonly open: ChartDecimal;
  readonly high: ChartDecimal;
  readonly low: ChartDecimal;
  readonly close: ChartDecimal;
};

export type InstrumentNewsLine = {
  readonly id: EntityId;
  readonly title: FreeText;
  readonly source: FreeText;
  readonly publishedAt: Timestamp;
  readonly url: ExternalUrl | undefined;
};

export type InstrumentDetailView = {
  readonly id: EntityId;
  readonly name: FreeText;
  readonly ticker: Ticker;
  readonly price: Money;
  readonly todayRate: PercentDisplay | undefined;
  readonly direction: "up" | "down" | "flat";
  readonly quotedAt: Timestamp;
  readonly candles: readonly InstrumentCandle[];
  readonly holding:
    | {
        readonly quantity: Quantity;
        readonly value: Money;
        readonly profit: Money;
        readonly profitRate: PercentDisplay;
        readonly stop: HoldingStopView | undefined;
      }
    | undefined;
  readonly news?: readonly InstrumentNewsLine[];
};

export type HoldingStopView = {
  readonly line: Money;
  readonly gapRate: PercentDisplay;
  readonly standing: "holding" | "price-below" | "breached";
};

export type { ThesisView, ThesisClaim, ThesisRevision } from "./thesis-view";
import type { ThesisView } from "./thesis-view";
export type OrderRequestOutcome =
  | "requested"
  | "symbol-frozen"
  | "outcome-unknown"
  | "presence-denied"
  | "switch-off"
  | "hourly-limit"
  | "market-closed"
  | "dialog-in-progress"
  | "cooldown"
  | "already-consumed"
  | "proposal-unavailable"
  | "conditions-changed"
  | "high-value-rejected"
  | "broker-rejected"
  | "unavailable"
  | "other";

type Load<T> = () => Promise<Result<T, IpcFailure>>;
type LoadFor<T> = (id: EntityId) => Promise<Result<T, IpcFailure>>;

export type WatchlistChange =
  | { readonly kind: "applied" }
  | { readonly kind: "rejected"; readonly reason: FreeText };

export type EstimateSources = {
  readonly signals: Load<SignalsView>;
  readonly scorecard: Load<ScorecardScreenView>;
  readonly ruleScorecard: Load<RuleScorecardView>;
  readonly instruments: Load<InstrumentListView>;
  readonly instrumentDetail: LoadFor<InstrumentDetailView>;
  readonly briefings: Load<BriefingsView>;
  readonly thesis: (
    id: EntityId,
    decision?: {
      readonly base_version: EntityId;
      readonly sequence: EntityId;
      readonly action: "confirm" | "reject";
    },
  ) => Promise<Result<ThesisView, IpcFailure>>;
  readonly requestOrderApproval: (
    proposal: EntityId,
    action?: "approve" | "retry-unknown",
  ) => Promise<Result<OrderRequestOutcome, IpcFailure>>;
  readonly addWatchlist: (
    ticker: Ticker,
  ) => Promise<Result<WatchlistChange, IpcFailure>>;
  readonly removeWatchlist: (
    instrument: EntityId,
  ) => Promise<Result<WatchlistChange, IpcFailure>>;
  readonly skipSignal: (
    card: EntityId,
    reason: InputValue,
  ) => Promise<Result<"recorded", IpcFailure>>;
  readonly skipSignalOccurrence: (
    card: EntityId,
    snapshot: EntityId,
    reason: InputValue,
  ) => Promise<Result<"recorded", IpcFailure>>;
};
