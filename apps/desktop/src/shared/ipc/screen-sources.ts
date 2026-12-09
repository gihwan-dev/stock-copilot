import {
  err,
  type ChartDecimal,
  type Currency,
  type EntityId,
  type FreeText,
  type Money,
  type PercentDisplay,
  type Quantity,
  type Result,
  type Ticker,
  type Timestamp,
} from "../lib";
import type {
  BriefingsView,
  EstimateSources,
  InstrumentDetailView,
  InstrumentListView,
  OrderRequestOutcome,
  ScorecardScreenView,
  SignalsView,
  ThesisView,
  WatchlistChange,
} from "./estimate-views";
import type {
  OrderSettingsDraft,
  ProfileDraft,
  RiskEditorSources,
  RiskSaveOutcome,
} from "./risk-editor";
import type { ImportantDisclosuresView } from "./disclosure-views";
import type { OrderHistoryView, OrderReconciliationView } from "./order-views";
import type { HoldingStopsView, UnrealizedPnl } from "./portfolio-views";
export type { HoldingStopReading, HoldingStopsView } from "./portfolio-views";
import type {
  RuleScorecardView,
  RuleSignalExportSummaryView,
} from "./rule-views";
import type { IpcFailure } from "./schema";
import type { WeeklyReviewView } from "./weekly-review-views";

type PriceDirection = "up" | "down" | "flat";
type SignedAmount = {
  readonly amount: Money;
  readonly rate: PercentDisplay;
  readonly direction: PriceDirection;
};

export type HoldingRow = {
  readonly id: EntityId;
  readonly name: FreeText;
  readonly ticker: Ticker | FreeText;
  readonly trading?: "trading" | "suspended" | undefined;
  readonly quantity: Quantity;
  readonly value: Money;
  readonly profit: SignedAmount;
  readonly observedAt?: Timestamp | undefined;
};

export type CurrencyValue = {
  readonly currency: Currency;
  readonly holdings: Money;
  readonly buyingPower: Money | undefined;
  readonly profit?: UnrealizedPnl | undefined;
};

export type PortfolioView = {
  readonly recordedAt: Timestamp;
  readonly connection: "live" | "stored";
  readonly totalApproximate: Money;
  readonly totalCoverage?: "complete" | "partial" | undefined;
  readonly exchangeRate:
    { readonly kind: "mid-rate"; readonly at: Timestamp } | undefined;
  readonly usdConversion?:
    | {
        readonly krwPerUsd: Money;
        readonly holdingsKrw: Money;
        readonly buyingPowerKrw: Money;
        readonly profitKrw?: SignedAmount | undefined;
      }
    | undefined;
  readonly currencies: readonly CurrencyValue[];
  readonly holdings: readonly HoldingRow[];
  readonly today: SignedAmount | undefined;
  readonly unrealized?: UnrealizedPnl | undefined;
  readonly holdingsWithoutCost?: ChartDecimal | undefined;
};

export type AllocationRow = {
  readonly id: EntityId;
  readonly kind?:
    | "holding"
    | "cash-krw"
    | "cash-usd"
    | "sector"
    | "etf-fund"
    | "cash"
    | "unclassified"
    | undefined;
  readonly label: FreeText;
  readonly value: Money;
  readonly weight: PercentDisplay;
  readonly weightRange: "below-unit" | "at-least-unit";
  readonly level: "normal" | "warning" | "over-cap" | null;
};

export type AllocationView = {
  readonly instruments: readonly AllocationRow[];
  readonly sectors: readonly AllocationRow[];
  readonly sectorRefresh: "pending" | "settled";
  readonly concentration: "balanced" | "concentrated";
  readonly recordedAt?: Timestamp | undefined;
};

export type TransactionKind =
  "buy" | "sell" | "dividend" | "deposit" | "withdrawal" | "fee" | "other";

type TransactionPresence = "present" | "vanished";

export type TransactionRow = {
  readonly id: EntityId;
  readonly settledAt: Timestamp;
  readonly name: FreeText;
  readonly kind: TransactionKind;
  readonly quantity: Quantity | undefined;
  readonly amount: Money;
  readonly presence: TransactionPresence;
};

export type TransactionsView = {
  readonly recordedAt: Timestamp;
  readonly rows: readonly TransactionRow[];
};

export type SelfCheckProblem =
  | "toss-key-invalid"
  | "toss-key-permission"
  | "toss-account-missing"
  | "ip-not-allowed"
  | "toss-key-shared"
  | "claude-missing"
  | "claude-signed-out"
  | "order-risk-notice"
  | "order-exchange-setting"
  | "order-dollar-shortage";

export type SelfCheckView =
  | { readonly kind: "clear" }
  | { readonly kind: "problem"; readonly problem: SelfCheckProblem };

export type CheckRecord = {
  readonly id: EntityId;
  readonly at: Timestamp;
  readonly check: FreeText;
  readonly detail: FreeText;
};

type AiRuntimeState =
  | { readonly kind: "ready" }
  | { readonly kind: "unavailable"; readonly reason: FreeText };

type AiLimitState =
  | { readonly kind: "available" }
  | { readonly kind: "waiting"; readonly resumesAt: Timestamp };

export type SourceStatus = {
  readonly id: EntityId;
  readonly name: FreeText;
  readonly lastSuccess: Timestamp | undefined;
};

export type AiUsageRow = {
  readonly id: EntityId;
  readonly task: FreeText;
  readonly tokens: ChartDecimal;
  readonly seconds: ChartDecimal;
};

export type ParseDropRow = {
  readonly id: EntityId;
  readonly source: FreeText;
  readonly stage: FreeText;
  readonly reason: FreeText;
  readonly detail?: FreeText | undefined;
  readonly droppedCount: ChartDecimal;
  readonly lastSeenAt: Timestamp;
};

export type StatusView = {
  readonly records: readonly CheckRecord[];
  readonly aiRuntime: AiRuntimeState;
  readonly aiLimit: AiLimitState;
  readonly sources: readonly SourceStatus[];
  readonly aiUsage: readonly AiUsageRow[];
  readonly parseDrops?: readonly ParseDropRow[] | undefined;
  readonly parseDropsTotal?: ChartDecimal | undefined;
  readonly webModel?: { readonly kind: "blocked" | "retrying" };
  readonly orderReconciliation?: OrderReconciliationView | undefined;
  readonly checkedAt?: Timestamp | undefined;
};

type Load<T> = () => Promise<Result<T, IpcFailure>>;

export type ScreenSources = EstimateSources &
  RiskEditorSources & {
    readonly portfolio: Load<PortfolioView>;
    readonly allocation: Load<AllocationView>;
    readonly importantDisclosures: Load<ImportantDisclosuresView>;
    readonly holdingStops: Load<HoldingStopsView>;
    readonly orders: Load<OrderHistoryView>;
    readonly transactions: Load<TransactionsView>;
    readonly selfCheck: Load<SelfCheckView>;
    readonly status: Load<StatusView>;
    readonly weeklyReview: Load<WeeklyReviewView>;
    readonly exportRuleSignals: Load<RuleSignalExportSummaryView>;
  };

const pending = <T>(): Load<T> => {
  const noData: IpcFailure = { kind: "command", error: { kind: "no-data" } };
  return (): Promise<Result<T, IpcFailure>> => Promise.resolve(err(noData));
};
export const pendingScreenSources: ScreenSources = {
  signals: pending<SignalsView>(),
  scorecard: pending<ScorecardScreenView>(),
  ruleScorecard: pending<RuleScorecardView>(),
  exportRuleSignals: pending<RuleSignalExportSummaryView>(),
  instruments: pending<InstrumentListView>(),
  instrumentDetail: pending<InstrumentDetailView>(),
  briefings: pending<BriefingsView>(),
  thesis: pending<ThesisView>(),
  requestOrderApproval: pending<OrderRequestOutcome>(),
  skipSignal: pending<"recorded">(),
  skipSignalOccurrence: pending<"recorded">(),
  addWatchlist: pending<WatchlistChange>(),
  removeWatchlist: pending<WatchlistChange>(),
  investorProfile: pending<ProfileDraft>(),
  orderSettings: pending<OrderSettingsDraft>(),
  saveInvestorProfile: pending<RiskSaveOutcome>(),
  saveOrderSettings: pending<RiskSaveOutcome>(),
  portfolio: pending<PortfolioView>(),
  allocation: pending<AllocationView>(),
  importantDisclosures: pending<ImportantDisclosuresView>(),
  holdingStops: pending<HoldingStopsView>(),
  orders: pending<OrderHistoryView>(),
  transactions: pending<TransactionsView>(),
  selfCheck: pending<SelfCheckView>(),
  status: pending<StatusView>(),
  weeklyReview: pending<WeeklyReviewView>(),
};
