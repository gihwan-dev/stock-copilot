mod money;
mod volatility;
pub use money::{Amount, AmountError, AmountInput, Currency, Money, MoneyError};
mod closing_change;
pub use closing_change::{
    ClosingChangeBreakdown, ClosingChangeDay, ClosingChangeHours, ClosingChangeLine,
    closing_change_breakdown, closing_change_day, closing_change_hours,
};
mod daily_change;
pub use daily_change::{DailyChange, DailyChangeError, daily_change, previous_session_close};
mod money_display;
pub use money_display::{
    DisplayDigits, DisplayDirection, DisplayMoney, DisplayMoneyChange, DisplayPrecision,
    DisplayPrecisionError, MoneyChange, display_amount, display_change, display_money,
    display_number, display_percent, display_probability_percent, display_quotient_percent,
    display_scorecard_percent,
};
mod compact_money;
pub use compact_money::{AmountScale, CompactMoney, display_compact_money};

mod account_id;
mod ai_job_id;
mod briefing_id;
pub use briefing_id::{BriefingId, BriefingKind};
mod briefing_figures;
pub use briefing_figures::{
    BriefingFigures, BriefingPosition, DailyBasis, FigureGap, HoldingFigures, TotalScope,
    briefing_figures, daily_basis,
};
mod briefing_window;
pub use briefing_window::{BriefingWindow, WindowCover, briefing_window};
mod briefing_importance;
pub use briefing_importance::{
    BriefingCauseKind, BriefingImportance, BriefingRate, CauseCertainty, ConfirmedCause,
    ExRightsNotice, ImportanceInput, ImportanceReason, ImportanceThresholds, ImportanceVerdict,
    ReportConflict, RiskDisclosureKind, ex_rights_notice, judge_importance, risk_disclosure_kind,
};
mod client_order_id;
mod instrument_id;
mod instrument_issuer;
mod instrument_mapping;
mod instrument_mapping_change;
mod instrument_master;
mod symbol;

pub use account_id::{AccountId, MaskedAccountNumber, MaskedAccountNumberError};
pub use ai_job_id::{AiJobId, AiJobIdError};
pub use client_order_id::{ClientOrderId, ClientOrderIdError};
pub use instrument_id::{InstrumentId, InstrumentIdError};
pub use instrument_issuer::{
    IdAdoption, IndependentInstrumentIdIssuer, InstrumentIdIssueError, IssuedInstrumentId,
    IssuerSequence, IssuerSequenceError, PersistedIssuerCursor, ReservationStatus,
};
pub use instrument_mapping::{
    InstrumentMappingError, InstrumentMappingRecord, InstrumentMappingStatus, InstrumentMappings,
    InstrumentSource, InstrumentSourceConflict, MappingAssignment, MappingLedgerIntegrityError,
    instrument_source_conflicts, plan_confirmed_identifier_change, plan_confirmed_link_correction,
    plan_confirmed_retirement_correction, verify_persisted_mapping_ledger,
};
pub use instrument_mapping_change::{
    ConfirmedIdentifierChange, ConfirmedLinkCorrection, ConfirmedRetirementCorrection,
    IdentityChangeConfirmation, IdentityChangeEvidence, IdentityConfirmationOrigin,
    MappingCorrectionConfirmation, MappingCorrectionEvidence, MappingHistoryEvent,
    MappingTransitionError, UserIdentityConfirmation,
};
pub use instrument_master::{InstrumentMaster, InstrumentMasterEntry, InstrumentMasterError};
pub use symbol::{Market, MarketCode, MarketError, Symbol, SymbolError, UnknownMarketCode};

mod ai_read_policy;
mod ai_wake;
mod cluster;
mod collected_item;
mod data_source;
mod disclosure;
mod news_clustering;
mod news_item;

pub use ai_read_policy::{
    AiBodyReadPolicy, AiBodyReadSettingError, AiBodyReadToggle, AiNewsInput,
    SourceAiBodyReadSettings, prepare_news_for_ai,
};
pub use ai_wake::{
    DisclosureAction, DisclosureGrade, DisclosureRevision, HoldingStatus, MovePercent,
    NewsBurstCount, TriggerJudgement, WakeThresholdError, WakeThresholds, WakeTrigger,
    daily_move_trigger, daily_move_trigger_with, disclosure_action, disclosure_revision,
    grade_disclosure, news_burst_trigger, news_burst_trigger_with,
};
pub use cluster::{Cluster, ClusterError};
pub use collected_item::{CollectedItem, InformationSource, UntrustedText, UntrustedTextError};
pub use data_source::{DataSource, DataSourceCategory};
pub use disclosure::{Disclosure, DisclosureKey, DisclosureSource, ReceiptNo, ReceiptNoError};
pub use news_clustering::{
    ClusterDecision, NewsClusterBook, StockNewsCluster, TimedNews, TitleBigrams, TitleSimilarity,
    dedupe_by_url,
};
pub use news_item::{NewsItem, NewsSource, NormalizedUrl, UrlError};

pub use disclosure::{DartReceiptNo, KindReceiptNo, SecEdgarReceiptNo};

mod thesis;
pub use thesis::{
    ChangeDisposition, ChangeReason, Claim, ClaimContent, ClaimId, ClaimRole, ClaimVerdict,
    CriterionAssessment, CriterionComparison, CriterionKind, CriterionMetric, CriterionObservation,
    CriterionValue, CriterionVerdict, Evidence, EvidenceRef, EvidenceUrl, HistoryAction,
    HistoryEntry, JudgedClaim, JudgedCriterion, KillCriterion, MachineCondition, ProposedChange,
    Thesis, ThesisError, ThesisOperation, ThesisPatch, ThesisStatus, ThesisVersion, ToolReference,
    UserDecision, UserReason,
};

mod numeric_input;
mod price;
mod quantity;
mod ratio;
pub use numeric_input::{NumericError, NumericInput};
pub use price::Price;
pub use quantity::Quantity;
pub use ratio::Ratio;

mod exact_arithmetic;
pub use exact_arithmetic::{ApproximateRatio, RatioQuotient};
mod estimate_return;
pub use estimate_return::{
    EstimateEntryError, EstimateEntryPrice, EstimateExcess, EstimateExitKind, EstimateReturn,
    EstimateReturnError, EstimateReturnFacts, estimate_return,
};
mod domain_time;
mod market_session;
pub use domain_time::{
    CalendarDate, CalendarDays, CalendarYear, DayNumber, MonthNumber, Nanosecond, OffsetSeconds,
    SpanSeconds, TimeError, TimeInterval, TimeIntervalError, TimeSpan, Timestamp, UnixSeconds,
    WeekPart, valuation_time,
};
pub use market_session::{
    AuctionBoundary, MarketCalendar, MarketCalendarError, MarketSegment, MarketSession,
    MarketSessionError, MarketState, MarketTradingStatus, MarketTransition, SessionData,
    SessionInformation, market_state_at,
};
mod probability;
pub use probability::{
    AiProbability, AiProbabilityError, AiProbabilityInput, Probability, ProbabilityError,
};

mod settled_row_set;
mod transaction;
mod transaction_kind;
pub use settled_row_set::{
    Reconciliation, ReconciliationError, RowChange, SettledRowSet, SettlementWindow,
    StoredTransaction, TransactionBatch,
};
pub use transaction::{
    AssetClass, Cancellation, IsinCode, Settlement, Transaction, TransactionData, TransactionError,
};
pub use transaction_kind::{
    TransactionCode, TransactionCodeError, TransactionKind, UnknownTransactionCode,
};

mod transaction_order;
pub use transaction::{
    AssetClassCode, CalculationEffect, TransactionAnomaly, TransactionPrice, UnknownAssetClassCode,
};

mod transaction_response;
pub use settled_row_set::{DisappearanceWarning, ReconciliationNotice, RowCount};
pub use transaction_response::{
    CompleteTransactionResponse, CompletionAttestation, TransactionFilter,
};
mod fx_rate;
pub use fx_rate::{FxPair, FxRate, FxRateError, FxRateKind, FxSource, FxValidity};
mod fx_conversion;
pub use fx_conversion::{
    ConvertedMoney, FxConversionError, KrwValuation, KrwValuationComponent, MidConvertedMoney,
    UnconvertedKrw, ValuationAccuracy,
};
mod order_quantity;
pub use order_quantity::{OrderValueError, SellOrderQuantity, WholeOrderQuantity};
mod order_price;
pub use order_price::{KrOrderPrice, UsOrderPrice};
mod order_amount;
pub use order_amount::UsdOrderAmount;
mod order_intent;
pub use order_intent::{OrderIntent, OrderSide, OrderTerms};

pub use order_intent::{OrderIntentError, ResolvedOrderInstrument};
pub use order_quantity::OrderWireValue;
mod candle;
mod quote;
mod volatility_arithmetic;
pub use candle::{
    AdjustmentBasis, Candle, CandleError, CandleObservation, CandlePeriod, CandleStatus,
    CandleTime, Ohlcv, PriceAdjustment,
};
pub use quote::{ClockAlignment, Quote, QuoteError};
pub use volatility::{SavedVolatility, Volatility, VolatilityError, VolatilitySamples};
pub use volatility_arithmetic::{AnnualVolatility, DailyVolatility};
mod proposal;
mod volatility_display;
mod volatility_reference;
pub use proposal::{
    CheckResult, Draft, Proposal, ProposalError, ProposalExecutionError, Validated,
    ValidationCheck, ValidationReport, ValidationReportResults,
};
mod proposal_id;
pub use proposal_id::ProposalId;
mod proposal_range;
pub use proposal_range::{
    ProposalPriceRange, ProposalRangeError, ProposalVolatility, TradingDayHorizon,
};

mod prevailing_price;
pub use prevailing_price::closed_estimate_reference;
mod proposal_facts;
pub use proposal::ExecutionToken;
pub use proposal_facts::{
    EstimateRangeFacts, PriceObservation, ProposalLifetime, ProposalLifetimeError,
};

mod holding;
mod holding_valuation;
mod portfolio;
mod portfolio_valuation;
pub use holding::{AcquisitionPrice, Holding, HoldingError, HoldingObservation, ReportedHolding};
pub use holding_valuation::{
    Comparison, ComputedHolding, EvaluationError, HoldingReturn, HoldingValuation, ValuationSource,
};
pub use portfolio::{BuyingPower, Portfolio, PortfolioError};
pub use portfolio_valuation::{
    AssetEstimate, CompleteTotal, IncompleteTotal, PortfolioValuation, Total, TotalCompleteness,
    ValuedHolding,
};

pub use holding::{DailyProfitLoss, ReturnBasis};
pub use holding_valuation::{HoldingComparisons, ReturnObservation, SelectedValue};
pub use portfolio::{CurrencyAmounts, PortfolioDailyProfitLoss, ReportedPortfolio};
pub use portfolio_valuation::{CurrencyEvaluation, HoldingCount, MetricTotal};

mod exclusions;
mod fund_kind;
mod trade_simulation;
pub use trade_simulation::{
    SimulatedFill, SimulatedTrade, TradeSide, TradeSimulation, TradeSimulationError, krw_exposures,
    room_to_cap, simulate_trades, valuation_fx_rate,
};
mod horizon;
mod investor_profile;
#[cfg(test)]
mod policy_fund_kind_tests;
mod weight_caps;
pub use exclusions::{
    ExcludedSecurityType, Exclusions, ExclusionsError, NonCommonShareExclusion, SectorId,
    SectorIdError,
};
pub use fund_kind::FundKind;
pub use horizon::{
    AdvancedHoursConfirmation, Horizon, HorizonSelection, HoursPermission, HoursPermissionState,
};
pub use investor_profile::{
    InvestorProfile, InvestorProfileError, RiskAppetite, SavedInvestorProfile,
};
pub use weight_caps::{ProfileWeight, ProfileWeightError, WeightCaps, WeightCapsError};

pub use exclusions::ExclusionDecision;
pub use weight_caps::WeightCapChange;

mod allocation;
mod sector_assignment;
pub use allocation::{
    Allocation, AllocationCurrency, AllocationDisplay, AllocationDisplayRange,
    AllocationDisplayUnits, AllocationEntry, AllocationError, AssetAllocation, AssetAllocations,
    AssetCountry, AssetInstrument, AssetWeight, CompositionWeight, HoldingsAllocations,
    HoldingsComposition,
};
pub use sector_assignment::{
    AllocationInstrument, AllocationSector, InstrumentClassification, SectorAssignment,
    SectorAssignments, SectorAssignmentsError,
};
mod corporate_action;
mod cost_basis;
mod lot;
pub use corporate_action::{
    CorporateAction, CorporateActionId, CorporateActionKind, DividendBasis, FractionalEntitlement,
    LotListing, LotTaxStatus,
};
pub use cost_basis::{CostBasisMethod, LotCost, LotUnitPrice};
pub use lot::{
    Lot, LotBook, LotCostCurrency, LotError, LotIdentity, SavedCorporateDelivery, SavedCostPool,
    SavedFractionalEntitlement, SavedLot, SavedLotBook, SavedLotRealization,
};
mod cost_basis_arithmetic;
pub use cost_basis_arithmetic::{IntegerText, QuantityShape, ShareQuantity};

pub use corporate_action::{ShareCount, ShareRatio};

pub use corporate_action::{CorporateDelivery, DeliveryStatus};
pub use lot::{CostPool, LotAssumption, LotRealization};
mod large_order;
mod order_summary;
mod order_summary_facts;
pub use large_order::{
    LargeOrderConfirmation, OrderAmountBasis, OrderExpectedAmount, OrderFxRates,
    OrderFxUnavailable, OrderKrwEstimate,
};
pub use order_summary::{
    OrderSummary, OrderSummaryError, PendingOrderConfirmation, SummaryLimitPrice, SummaryQuantity,
};
pub use order_summary_facts::{
    AccountDisplayFact, AccountLookupDisplayRow, ClientOrderPrefix, ConfirmedOrderFee,
    DisplayInstrumentName, DisplayInstrumentNameError, EstimatedOrderFee, InstrumentNameFact,
};

mod calibration;
mod calibration_arithmetic;
pub use calibration::{
    BrierComparison, BrierScore, BrierTally, CalibrationPriorStrength, brier_comparison,
    shrunk_toward_base,
};
pub use calibration::{
    CalibratedProbability, Calibration, CalibrationBin, CalibrationBinStats, CalibrationCapacity,
    CalibrationCount, CalibrationError, CalibrationEstimate, CalibrationEstimateId,
    CalibrationEvidence, CalibrationFact, CalibrationInstant, CalibrationInterval, CalibrationKey,
    CalibrationLedgerHead, CalibrationModel, CalibrationOutcome, CalibrationPosition,
    CalibrationReadiness, CalibrationSnapshot, CalibrationTable, ConservativeCalibration,
    EligibleCalibration, ModelIdentityPart, SavedCalibrationFact,
};

mod policy;
pub use policy::{
    Policy, PolicyBuyDecision, PolicyBuyLimit, PolicyCandidate, PolicyCostFit, PolicySellDecision,
    PolicyViolation,
};

mod policy_settings;
pub use policy_settings::{
    PolicyConcentration, PolicyHoldingCount, PolicyPrinciple, PolicySecurityFacts, PolicyText,
    PolicyTextError,
};
mod base_probability;
mod estimate_task;
pub use base_probability::{BaseProbability, EstimateDistance};
mod base_probability_backtest;
pub use base_probability_backtest::{BacktestError, BacktestHorizon, BaseProbabilityBacktest};
pub use estimate_task::{EstimateContext, EstimateTask, NoEstimateTask, SavedEstimateTask};

mod estimate_outcome;
mod estimate_outcome_arithmetic;
pub use estimate_outcome::{
    EstimateOutcome, OutcomeAdjustment, OutcomeCorporateAction, OutcomeEvidence, OutcomeFailed,
    OutcomeFailure, OutcomePending, OutcomeState, OutcomeSuccess, OutcomeUnavailable,
    SavedEstimateOutcome, SavedOutcomeAdjustment, SavedOutcomeEvidence, estimate_maturity,
};
mod thresholds;
mod thresholds_arithmetic;
mod trade_cost;
mod trade_cost_arithmetic;
pub use thresholds::{
    Margin, NoThresholds, SavedCostEligibleTask, ThresholdDisplay, ThresholdKind, Thresholds,
};
pub use trade_cost::{CommissionRateFact, CostRate, TradeCost, TradeCostError, TradeTaxFact};

mod trade_cost_period;
pub use thresholds::{CostEligibleTask, SignalCondition};
pub use trade_cost_period::{CommissionValidity, EstimateCostPeriod};

mod cash_ledger;
mod external_flow;
pub use cash_ledger::{
    CashComparison, CashDifference, CashLedger, CashLedgerInput, CashLedgerState, CashUnavailable,
    ComparisonCash,
};
pub use external_flow::{
    ConfirmedFlowDay, ConfirmedFlowPeriod, ExternalFlow, ExternalFlows, FlowCalendar, FlowDay,
    FlowDirection, FlowPeriod, FlowUncertainty, SavedConfirmedFlowPeriod, SavedExternalFlow,
};

mod cash_ledger_evidence;
pub use cash_ledger_evidence::LedgerEvidence;
mod external_flow_classification;
pub use external_flow_classification::{
    TransferClassification, TransferClassificationError, TransferClassificationKind,
    TransferOccurrence, UserTransferConfirmation,
};

mod concentration;
pub use concentration::{
    Concentration, ConcentrationArithmeticError, ConcentrationDisplay, ConcentrationError,
    ConcentrationErrorKind, ConcentrationHhi, ConcentrationKind, ConcentrationMetrics,
    ConcentrationStatus, ConcentrationThreshold, ConcentrationThresholdError, ConcentrationWarning,
    ConcentrationWeight, EffectiveInstrumentCount,
};
mod concentration_arithmetic;

mod signal_decision;
pub use signal_decision::{
    BuySignal, NoSignalReason, RaisedSignal, SellSignal, SignalAssessmentFacts, SignalBasis,
    SignalContext, SignalDecision, SignalEstimate, SignalOperation, SignalPreparationError,
    SignalSourceLedger, SignalTransition, SignalTransitionError, SignalUnavailable,
    signal_transition,
};
mod daily_profit;
mod daily_profit_account;
mod valuation_snapshot;
mod valuation_snapshot_calendar;
mod valuation_snapshot_cash;
pub use daily_profit::{
    HoldingsDailyCurrency, HoldingsDailyOrigin, HoldingsDailyProfit, HoldingsDailySelection,
    SnapshotPrevious,
};
pub use daily_profit_account::{AccountChange, AccountCurrencyChange, AccountKrwChange};
pub use valuation_snapshot::{ObservedCloseEvidence, ObservedCloseRequirement};
pub use valuation_snapshot::{
    SavedSnapshotPosition, SavedValuationSnapshot, SnapshotInstrumentHistory, SnapshotPosition,
    ValuationSnapshot,
};
pub use valuation_snapshot_calendar::regular_session_candle_status;
pub use valuation_snapshot_calendar::{
    SnapshotCalendar, SnapshotDates, SnapshotError, SnapshotObservation, SnapshotPriceBasis,
    SnapshotSource,
};
pub use valuation_snapshot_cash::{SnapshotCashBasis, SnapshotLedgers};

mod broker_account;
pub use broker_account::{
    BrokerAccountKind, BrokerAccountRow, BrokerAccountSelection, BrokerAccountTypeCode,
    UnknownBrokerAccountKind, select_brokerage_account,
};
mod cash_observation;
pub use cash_observation::{CashObservation, portfolio_from_cash_observations};
mod scorecard;
mod scorecard_arithmetic;
pub use scorecard::{
    Scorecard, ScorecardBin, ScorecardComparisonCount, ScorecardDisplay, ScorecardError,
    ScorecardMetrics, ScorecardPending, ScorecardPoint,
};

mod scorecard_input;

mod scorecard_deferred;
pub use scorecard_deferred::{
    ScorecardDeferredBin, ScorecardDeferredBrier, ScorecardDeferredCount, ScorecardDeferredDisplay,
    ScorecardDeferredNumber, ScorecardDeferredPoint,
};
pub use scorecard_input::{
    ScorecardCount, ScorecardCounts, ScorecardObservation, ScorecardPromptId, Scorecards,
};
mod signal_submission;
pub use signal_submission::{
    SignalSubmission, SignalSubmissionError, SignalTaskKey, SubmittedCalibration,
    calibrate_signal_submission,
};
mod signal_timing;
pub use signal_timing::SignalTiming;
mod rule_signal;
pub use rule_signal::{
    BenchmarkFreshness, BuyConditionKind, BuyRuleInputs, BuyRuleReport, BuyRuleVerdict,
    ConditionCheck, ConditionOutcome, HoldingEntry, RiskDisclosureFact, RuleJudgement,
    RuleShortfall, SignalRule, StopJudgement, TrailingStopLine, TrailingStopOutcome, VolumeOutcome,
    assess_buy_rule, assess_trailing_stop, benchmark_freshness, estimated_entry, holding_entry,
    latest_settled_date,
};
mod stop_preview;
pub use stop_preview::{StopPreview, StopStanding, stop_preview};
mod order_size;
mod signal_sizing;
pub use signal_sizing::{
    SignalSizing, SignalSizingFacts, SignalSizingGap, SignalWeightGap, signal_sizing,
};

mod performance;
mod performance_arithmetic;
pub use performance::{
    Performance, PerformanceCurrency, PerformanceError, PerformancePeriod, TwrMethod,
};
pub use performance_arithmetic::PerformanceValue;
mod benchmark;
pub use benchmark::{BenchmarkDividends, BenchmarkKind, BenchmarkObservation, BenchmarkSeries};
mod performance_contract;
mod performance_history;
pub use performance_history::{
    CashAnchor, DayFx, PerformanceSpan, WindowDay, WindowLedger, anchored_window_ledger,
    day_price_evidence, derived_window_ledger, last_valuation_date, performance_max_drawdown,
    performance_window, recompute_window_day, recompute_window_day_with_fallback,
    settled_cash_through, window_dates,
};
mod performance_risk;
pub use performance_risk::{
    BetaMetric, PerformanceBeta, PerformanceRisk, RiskMetric, performance_beta,
    performance_volatility,
};
mod cash_observation_failure;
pub use broker_account::{
    BrokerAccountKeySelection, BrokerAccountNumberInput, BrokerAccountRows, BrokerAccountRowsError,
    select_brokerage_account_by_id,
};
pub use cash_observation_failure::{
    CashAccessDenial, CashMissingData, CashObservationFailure, CashObservationFailures,
    CashReadCapability, CashRequestRejection, CashResponseMismatch, CashRetryDelay,
    CashUnavailableCause, cash_observation_failures,
};
mod known_market;
mod master_instrument;
pub use known_market::{KnownMarket, UnknownKnownMarket};
pub use master_instrument::{
    CommonShare, KoreanMasterDetail, LiquidationTrading, ListingStatus, MasterCode,
    MasterInstrument, MasterInstrumentError, MasterInstrumentFacts, MasterInstrumentRow,
    MasterSecurityType, MasterTradingState, NxtTrading, QuoteInstrument, SavedQuoteInstrument,
    SecurityTypeKnowledge, TradingSuspension,
};
mod master_order_gate;
pub use master_order_gate::{MasterOrderGateFacts, NxtSupport};

mod domain_event;
pub use domain_event::{DomainEvent, DomainEventKind};
mod buy_quantity;
mod buy_quantity_arithmetic;
mod buy_signal_history;
mod investment_principles;
pub use investment_principles::{
    CashFloor, ConcentrationFloor, InvestmentPrinciples, PrincipleNote, PrincipleNoteError,
};
mod concentration_policy;
pub use buy_quantity::{
    BuyQuantityConstraint, BuyQuantityDecision, BuyQuantityFacts, BuyQuantityPlan, NoBuyQuantity,
    calculate_buy_quantity, calculate_buy_quantity_with_history,
};
pub use buy_signal_history::{BuySignalOccurrenceId, BuySignalRecord, CurrentBuySignal};
pub use concentration_policy::concentration_for_policy;
mod buy_minimum_unit;
mod buy_plan_price;
pub use buy_minimum_unit::MinimumBuyUnit;
pub use buy_plan_price::{
    BuyPlanOrderPrice, BuyPlanOrderPriceKind, PriceBoundBuyPlan, check_buy_plan_order_price,
};

pub use benchmark::BenchmarkWeights;
pub use performance_risk::PerformanceWeeks;

mod sellable_quantity;
pub use sellable_quantity::{
    SellableQuantityDecision, SellableQuantityError, SellableQuantityFact, check_sellable_quantity,
};
mod broker_order_status;
pub use broker_order_status::{BrokerOrderStatus, OrderOpenState};
mod broker_order;
pub use broker_order::{BrokerOrder, BrokerOrderError, BrokerOrderId, BrokerOrderRow};
mod broker_order_set;
pub use broker_order_set::{
    BrokerOrderSet, OpenOrderCoverage, OppositeOpenOrder, opposite_open_order,
};
mod stock_warnings;
pub use stock_warnings::{StockWarning, StockWarningDecision, StockWarnings, check_stock_warnings};
mod broker_order_fields;
pub use broker_order_fields::{
    BrokerOrderMoney, BrokerOrderPrice, BrokerOrderSize, BrokerOrderTime, BrokerOrderType,
    BrokerTimeInForce, UnfilledQuantity,
};
mod orderbook;
pub use orderbook::{
    BestQuote, Orderbook, OrderbookError, OrderbookInput, OrderbookInputOrder, OrderbookLevel,
    OrderbookLevelInput, OrderbookTimeAlignment,
};
mod tick_size;
pub use tick_size::{TickAlignment, TickRounding, TickSize, TickSizeError};
mod price_limits;
pub use price_limits::{
    PriceLimitCheck, PriceLimitRange, PriceLimits, PriceLimitsError, PriceLimitsInput,
};
mod tick_size_table;
pub use tick_size_table::{TickTable, TickTableSource, round_to_tick, tick_alignment};
mod market_index;
pub use market_index::{
    IndicatorCandleRow, IndicatorChange, IndicatorCode, IndicatorMarket, IndicatorSource,
    IndicatorUnit, IndicatorValue, MarketDataError, MarketIndicatorCandle, MarketIndicatorQuote,
    MarketObservation, ObservationAlignment,
};
mod market_ranking;
pub use market_ranking::{
    RankingBasis, RankingCoverage, RankingDuration, RankingItem, RankingKind, RankingLimit,
    RankingOrdinal, RankingRow, RankingUnit, StockRanking, validate_market_symbol,
};
mod investor_flow;
pub use investor_flow::{
    FlowFinality, FlowInterval, FlowItem, FlowNet, FlowSubject, FlowUnit, ForeignInvestorScope,
    InvestorClass, InvestorFlow,
};
mod sector_composition;
pub use investor_flow::{
    FlowBalance, FlowLevel, MarketFlowRecordInput, MarketFlowRow, StockFlowRecordInput,
    StockFlowRow,
};
pub use investor_flow::{SignedFlowKrw, SignedFlowShares};
pub use market_index::{IndexPoints, IndicatorYieldPercent, UnclassifiedIndicatorValue};
pub use market_index::{
    IndicatorCandleStatus, IndicatorDisplay, IndicatorDisplayText, IndicatorVolume,
};
pub use market_ranking::RankingResponseInput;
pub use market_ranking::{RankingCautionFilter, RankingChange, RankingContinuity};
pub use sector_composition::{SectorAmount, SectorMember, SectorStockRow};
pub use sector_composition::{SectorComposition, SectorCompositionScope};

mod storage_records;
pub use storage_records::{RiskChange, SyncOutcome, SyncRecord};

mod signal_return_contract;

mod bootstrap;
pub use bootstrap::{BootstrapInterval, BootstrapSeed, EdgeDirection, EdgeInterval};

mod virtual_exit;
pub use virtual_exit::{VirtualExit, VirtualExitFill, virtual_exit};

mod signal_return;
pub use signal_return::{ScorecardEdge, SignalReturnCount};
pub use signal_return::{
    SignalReturn, SignalReturnCost, SignalReturnError, scorecard_edge, signal_return,
};
pub use trade_cost::signal_return_cost;

mod signal_return_scenarios;
pub use virtual_exit::{MaturityExit, StopExit, TargetExit};
pub use virtual_exit::{VirtualExitSignal, VirtualExitSignalError};

pub use estimate_outcome::virtual_exit_adjustment;

mod signal_benchmark;
pub use signal_benchmark::SignalBenchmark;
pub use signal_return::ScorecardReturnObservation;

mod signal_return_boundaries;

mod scorecard_return;
pub use scorecard_return::{
    EstimateOutcomeReturnInput, OutcomeReturnSummary, ScorecardReturnSummary,
    estimate_outcome_direction, estimate_outcome_return_summary, summarize_scorecard_returns,
};

pub use bootstrap::BootstrapValue;

pub use bootstrap::{WithheldCount, WithheldReason};
pub use signal_return::BenchmarkAlignment;

mod signal_return_review;

pub use virtual_exit::VirtualExitMoment;

mod scorecard_signal;
pub use scorecard_signal::{
    ScorecardSignalDirection, ScorecardSignalIdentity, ScorecardSignalRecord, ScorecardTaskId,
};

pub use signal_return::{SignalExcess, SignalReturnBasis};
mod scorecard_signal_review;

mod net_purchase;
mod net_purchase_closed;
mod net_purchase_daily;
pub use net_purchase::{
    NetPurchaseError, NetPurchaseIncomplete, NetPurchaseInputError, NetPurchaseScope, NetPurchases,
    proven_net_purchase_amount, proven_net_purchases,
};
pub use net_purchase_closed::{ClosedOrderCompleteness, ClosedOrderIncomplete, ClosedOrderSet};
pub use net_purchase_daily::{
    HoldingsDailyWithOrders, OrderDailyComparison, OrderDailyCurrency,
    compare_holdings_daily_profit_with_orders, holdings_daily_profit_with_orders,
};

mod sell_quantity;
pub use sell_quantity::{
    NoSellQuantity, SellQuantityMode, SellQuantityPlan, SellTarget, calculate_sell_quantity,
};
mod sell_draft_quantity;
pub use sell_draft_quantity::{
    NoSellDraftQuantity, SellDraftQuantityAdjustmentError, SellDraftQuantityDecision,
    SellDraftQuantityFacts, SellDraftQuantityPlan, SellQuantityAdjustment, SellQuantityConstraint,
    calculate_sell_draft_quantity, calculate_sell_draft_quantity_with_history,
    sell_signal_matches_reassessed,
};

mod limit_price;
mod sell_quantity_review;
pub use limit_price::{CalculatedLimitPrice, LimitPriceError, calculate_limit_price};
mod limit_price_order;
mod limit_price_review;
pub use limit_price_order::{
    CalculatedSellOrder, SellExecutionPrice, SellOrderCalculationError, bind_sell_limit,
    bind_sell_market,
};

mod limit_price_policy;
pub use limit_price_order::sell_order_into_intent;
pub use limit_price_policy::{
    MarketOrderPolicy, SavedMarketOrderPolicy, SavedMarketOrderSetting,
    default_market_order_policy, restore_market_order_policy,
};

mod index_benchmark;
mod limit_price_revision;
pub use index_benchmark::{finalize_index_day, index_benchmark_series};
mod indicator_day;
pub use indicator_day::{
    IndicatorDayAge, IndicatorDayError, indicator_day_age, settle_indicator_day,
};

mod sector_selection;
pub use sector_selection::{
    SectorAssignmentReason, SectorMembership, SectorSelectionError, SectorSelectionRule,
    sector_assignment_from_compositions, sector_assignment_reason, sector_assignments_membership,
    sector_assignments_reason, sector_membership, sector_selection_rule,
};

mod market_query_facts;
pub use market_query_facts::{
    InvestorGroupRow, InvestorRankingGroup, InvestorTradingRankings, NetTradingDirection,
    NetTradingItem, NetTradingList, NetTradingRow, SectorCatalog, SectorDepth, SectorDetail,
    SectorEtf, SectorEtfRow, SectorEtfs, SectorMetadata, SectorMetadataRow, SectorRanking,
    SectorRankingItem, SectorRankingRow, SectorRate, SectorRateRow,
};

mod unknown_order_resolution;
pub use unknown_order_resolution::{
    UnknownOrderFacts, UnknownOrderResolution, resolve_unknown_order,
};
mod trade_cost_confirmation;
pub use trade_cost_confirmation::{
    ConfirmedTradeCost, EstimatedTradeCost, TradeCostDisplay, trade_cost_display,
};
mod order_progress;
pub use order_progress::{
    OrderProgress, OrderProgressChange, order_progress, order_progress_change,
};
mod order_reconciliation;
pub use order_reconciliation::{
    BrokerOrderCoverage, LocalSubmission, LocalSubmissionResult, ReconciliationIssue,
    ReconciliationReport, ReconciliationStatus, reconcile_orders,
};
mod order_button;
pub use order_button::{
    OrderButtonHiddenReason, OrderButtonState, ProposalAvailability, order_button_state,
    saved_order_permission,
};
mod risk_settings;
pub use risk_settings::{OrderPermission, RiskSettings};

mod supply_values;
pub use supply_values::{SupplyKrw, SupplyRate, SupplyShares, SupplySignedShares};
mod supply_context;
pub use supply_context::{CreditSide, ProgramContext, SupplyContext, SupplyRatio};
mod program_trade;
pub use program_trade::{ProgramTrade, ProgramVolume};
mod credit_trade;
pub use credit_trade::{CreditDetail, CreditTrade};
mod short_selling;
pub use short_selling::ShortSelling;
mod securities_lending;
pub use securities_lending::SecuritiesLending;

mod transaction_sync;
pub use transaction_sync::{DailyFullInspection, TransactionSyncTimeError, daily_full_inspection};

pub use settled_row_set::recent_transaction_window;
mod estimate_assignment;
pub use estimate_assignment::{
    EstimateAssignmentError, EstimateAssignments, EstimateConsumption, IssuedEstimateTask,
    IssuedEstimateTaskId, SavedIssuedEstimateTask,
};
mod estimate_record;
pub use estimate_record::{
    EstimateMetadata, EstimateMetadataError, EstimateNarrative, EstimatePrompt,
    EstimateRecordError, EstimateSourceStatus, EstimateSubmissionRecord, EvidenceBundleId,
    PromptHash,
};

pub use settled_row_set::{
    FullInspectionCompletion, FullInspectionCompletionError, FullInspectionError,
    FullInspectionPlan, FullInspectionProgress, FullInspectionStatus, InspectionRangeDays,
    InspectionRangeResult, InspectionReportError, split_full_inspection,
};

mod valuation_gap;
mod valuation_price_evidence;
pub use valuation_gap::{ValuationCalendarDay, ValuationDayResult, ValuationGapPlan};
pub use valuation_price_evidence::{
    ValuationAmountPresence, ValuationPriceEvidence, valuation_amount_presence,
};

mod valuation_recompute_contract;

mod deep_research;
pub use deep_research::{
    EvidenceBundle, EvidenceBundleError, EvidenceItem, EvidenceItemId, EvidenceItemIdError,
    EvidenceKind, ResearchTopic, research_search_plan,
};

mod deep_research_claims;
pub use deep_research_claims::{
    CitedEvidence, ClaimCheckBasis, ClaimSupport, ResearchClaim, ResearchClaimError,
    ResearchClaimText, ResearchDraft, ResearchStance, VerifiedClaim,
};

mod deep_research_review;
pub use deep_research_review::{
    ResearchCount, ResearchSourceWarning, ResearchTally, research_source_warnings,
    tally_research_claims,
};

mod deep_research_window;
pub use deep_research_window::{DeepResearchWindow, deep_research_window};

mod candidate_discovery;
pub use candidate_discovery::{
    CapBand, DiscoveryCandidate, DiscoveryExclusion, DiscoveryInput, DiscoveryQuota, DiscoverySeed,
    DiscoverySlots, DiscoverySource, DiversifiedDiscoveryConfig, DiversifiedDiscoveryInput,
    EvidenceGrounds, SectorCapLimit, discovery_exclusion, select_discovery_candidates,
    select_diversified_candidates, warning_exclusion,
};

mod weekly_review;
pub use weekly_review::{WeeklyReviewSlot, weekly_review_slot};

mod paired_comparison;
pub use paired_comparison::{PairingDecision, PairingRate, PairingRateError, paired_sample};

mod valuation_day_inputs;
pub use valuation_day_inputs::{DayCashLedger, ValuationDayHistory, ValuationDayInputs};

mod valuation_recompute;
pub use valuation_recompute::{
    DatedSnapshotLedgers, ValuationHistoryEvidence, ValuationRecomputeInput,
};

mod estimate_restore;
pub use estimate_restore::{
    EstimateDisplayFacts, EstimateRestoreError, EstimateRestoreEvidence, HistoricalEstimate,
    StoredEstimateEvidence,
};

mod draft_restore;
pub use draft_restore::{
    DraftOriginalFacts, DraftRestoreError, DraftRestoreEvidence, StoredPriceIdentity,
    StoredPriceObservation,
};

mod historical_signal_context;
mod signal_restore;
pub use historical_signal_context::{
    HistoricalBuyingPower, HistoricalBuyingPowerState, HistoricalCashMoney,
    HistoricalClassificationError, HistoricalClassifications, HistoricalHolding,
    HistoricalPortfolio, HistoricalPortfolioError, HistoricalPortfolioFacts,
    HistoricalSectorAssignment, HistoricalSecurityType,
};
pub use signal_restore::{
    HistoricalBuySignal, HistoricalSellSignal, HistoricalSignal, HistoricalSignalContext,
    HistoricalSignalDirection, HistoricalSignalLimit, HistoricalSignalOccurrence,
    HistoricalSignalQuantity, SignalDisplayFacts, SignalOccurrenceRestoreError, SignalRestoreError,
    SignalRestoreEvidence, StoredSignalEvidence, StoredSignalOccurrence,
    signal_transition_from_history,
};

mod draft_order_intent;
pub use draft_order_intent::{
    DraftOrderIntent, HistoricalDecimalText, HistoricalOrderAmount, HistoricalOrderTerms,
    HistoricalSellQuantity, HistoricalWholeQuantity,
};
mod web_search_query;
pub use web_search_query::{
    ApprovedWebSearchQuery, RejectedWebSearchQuery, SensitiveAccountNumber, SensitiveContextError,
    SensitivePersonalName, WebSearchCandidateQuery, WebSearchDigestError, WebSearchInspection,
    WebSearchQueryDigest, WebSearchQueryText, WebSearchRejectionReason, WebSearchSensitiveContext,
    inspect_web_search_query,
};
mod order_query_proof;
pub use order_query_proof::{
    ClosedOrderCompletenessProof, ClosedOrderPageCollector, ClosedOrderQueryScope,
    OpenOrderCollector, OpenOrderQueryScope, OrderDateFilter, OrderPageBoundary,
    OrderPageExhaustion, OrderQueryFilterState, OrderRowIntake, OrderSymbolFilter,
    OrderedAtDateBounds, ProvenClosedOrderSet,
};
mod external_url;
pub use external_url::{
    AuthorizedExternalUrl, CanonicalHttpsUrl, ExternalUrlAllowance, ExternalUrlHost,
    ExternalUrlInput, ExternalUrlPath, ExternalUrlPort, ExternalUrlQuery, ExternalUrlRejection,
    ExternalUrlScheme, FixedExternalUrl, ParsedExternalUrl,
};
mod order_gate;
pub use order_gate::{GateCheckDecision, OrderGateFacts, recheck_intent_gate, validate_proposal};
mod order_rate_limit;
pub use order_rate_limit::{
    HourlyOrderLimit, HourlyOrderLimitError, OrderCount, OrderRateDecision,
    evaluate_hourly_order_limit,
};
mod macro_regime;
pub use macro_regime::{
    HoldingMacroExposure, MacroFactorZScores, MacroSeriesShape, MacroStance, MemberCount,
    PortfolioMacroFit, SectorTurnoverVerdict, StandardIndustryGroup, classify_sector_turnover,
    equal_portfolio_weight, evaluate_portfolio_macro_fit, macro_factor_z_score,
    monthly_macro_factor_z_score,
};
mod quant_inputs;
pub use quant_inputs::{
    AnnualFinancials, DailyPriceFeatures, FinancialsExtraction, QuantStockSources, StatementLayout,
    assemble_quant_stock_input, extract_annual_financials, extract_annual_financials_for_layout,
    extract_annual_financials_or_zero_cash, extract_financial_sector_annuals,
    extract_treasury_stock_abs, scoring_statement_layout, statement_layout, summarize_daily_prices,
};
mod quant_score;
pub use quant_score::{
    CautionReason, ConsecutiveOperatingLoss, CrossSectionSampleBasis, FactorZScore, HardFilterCode,
    KrFlowInputs, MarketWarningState, MetricDirection, NegativeEquityClass, QuantPositionRole,
    QuantScore, QuantScoredRow, QuantSectorBucket, QuantStockInput, RecommendationGrade,
    ReplacementHint, ReviewTier, SecurityEligibility, SettledBarCount, TrendHealth,
    classify_negative_equity, evaluate_hard_filters, robust_standardize, score_market_universe,
    vecdeque_median,
};
mod event_priced_in;
pub use event_priced_in::{
    AllowedDisplayToken, NewsNoiseVerdict, PostAuditVerdict, SimHashSignature,
    audit_research_output, classify_news_headline_noise, compute_simhash64,
    is_near_duplicate_simhash,
};
mod signal_watch_state;
pub use rule_signal::{
    RuleMeasurements, RuleSignalAssessment, RuleSignalDirection, RuleSignalSnapshot,
    RuleSignalSnapshotId, RuleSignalSnapshotIdError, RuleSignalSnapshotIdentity,
    RuleSignalSnapshotParts, RuleStopState, RuleVersion, RuleVersionError, measure_rule_signal,
};
pub use signal_watch_state::{
    DisclosureReading, GaugeCapFlag, HeldWatchInputs, HysteresisLatch, JudgedSampleCount,
    MetConditionCount, NaturalFrequencyHits, ProbabilityGaugeFacts, RiskDisclosureClearance,
    SampleReadinessStage, ShortfallMeasurement, UnheldWatchAssessment, UnheldWatchInputs,
    WatchBuyInputs, WatchCardState, WatchTransition, assess_unheld_watch,
    build_probability_gauge_facts, build_task_gauge_facts, classify_sample_readiness,
    evaluate_unheld_from_rule_inputs, step_held_watch_state, step_unheld_watch_state,
};
mod rule_signal_outcome;
pub use rule_signal_outcome::{
    OutcomeHorizon, OutcomeHorizonError, ResolvedRuleOutcome, ResolvedRuleOutcomeParts,
    RuleOutcomeEntryBasis, RuleOutcomeExitKind, RuleOutcomeUnavailable, RuleSignalOutcome,
    RuleSignalOutcomeInput, RuleSignalOutcomeRecord, StoredRuleOutcomeState, TradingDayCount,
    evaluate_rule_signal_outcome,
};
mod rule_signal_scorecard;
pub use rule_signal_scorecard::{
    RULE_SCORECARD_MIN_SAMPLES, RuleDirectionScore, RuleHorizonScore, RuleInterval,
    RuleResponseGroup, RuleResponseScore, RuleReturnSummary, RuleSampleCount, RuleScorecardEntry,
    RuleSignalScorecard, RuleSnapshotHead, RuleSummary, RuleVersionMix, SignalResponse,
    SignalResponseKind, link_current_snapshot, rule_signal_scorecard,
};
mod rule_signal_export;
pub use rule_signal_export::{
    ExportHorizonOutcome, RuleSignalExportBundle, RuleSignalExportCount, RuleSignalExportEntry,
    RuleSignalExportEntryParts, RuleSignalExportEvidence, RuleSignalExportEvidenceParts,
    RuleSignalExportHorizon, RuleSignalExportJson, RuleSignalExportSchema, RuleSignalKind,
};
mod unrealized_pnl;
pub use unrealized_pnl::{UnrealizedGap, UnrealizedPnl, UnrealizedSummary, unrealized_summary};
mod preferred_share;
pub use preferred_share::{
    IssuerStem, korean_preferred_parent_map, preferred_issuer_stems,
    resolve_korean_parent_common_share,
};
mod journal;
#[cfg(test)]
mod non_common_tests;
pub use journal::{
    JournalDay, JournalEntry, JournalEntryId, JournalReviewCutoff, JournalText, JournalTextError,
    journal_date, journal_days, journal_review_days,
};
mod journal_links;
pub use journal_links::{
    JournalReview, JournalReviewCount, JournalReviewId, JournalSymbol, JournalSymbolBook,
    REVIEWS_PER_ENTRY,
};
