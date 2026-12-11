export type {
  BrandError,
  Count,
  EntityId,
  ExcerptActivation,
  Ticker,
  Timestamp,
  UiText,
} from "./brand";
export {
  parseCount,
  parseEntityId,
  parseTicker,
  parseCoreTicker,
  parseTimestamp,
} from "./brand";
export type { Locale, MessageKey } from "./messages";
export { text } from "./messages";
export type {
  Currency,
  DecimalParseError,
  Money,
  Price,
  PercentDisplay,
  Probability,
  Quantity,
  Ratio,
} from "./money";
export {
  parseMoney,
  parsePrice,
  parsePercentDisplay,
  parseProbability,
  parseQuantity,
  parseRatio,
} from "./money";
export type { Err, Ok, Result } from "./result";
export { err, ok } from "./result";
export type { InputValue } from "./brand";
export { emptyInputValue, parseInputValue } from "./brand";

export type { ChartDecimal, ChartCoordinate, ChartPath } from "./brand";
export { parseChartDecimal, chartCoordinate, chartPath } from "./brand";
export type { FreeText, FreeTextFold, ExternalUrl, PanelShare } from "./brand";
export {
  appendFreeText,
  foldFreeText,
  clampPanelShare,
  emptyFreeText,
  layoutPercent,
  panelShareText,
  parseCanvasColor,
  parseExternalUrl,
  parseFreeText,
  screenPx,
} from "./brand";
export {
  candleTools,
  type CandleThemePalette,
  type CanvasCandleMark,
  type CandleCanvasScene,
} from "./canvas-chart";
export {
  coreInvalidationPlans,
  queryKeys,
  screenKeys,
  settingsKeys,
  type AppQueryKey,
  type AppRoutePath,
} from "./query-keys";
export {
  chatIdSchema,
  countSchema,
  externalUrlSchema,
  freeTextSchema,
} from "./brand";
export type {
  DockLoadingReveal,
  DockWidgetSlot,
  DockWidgetLoading,
} from "./dock-panels";
export { dockLoadingPace, revealedDockLoading } from "./dock-panels";
export type { DockTabMeasure, DockTabRoom } from "./dock-tab-room";
export { dockTabMeasure, nextDockTabRoom } from "./dock-tab-room";
export {
  defaultDock,
  dockPanels,
  dockProfileQueries,
  dockTab,
  parseDockPanel,
  restoreDock,
  type DockPanel,
  type DockProfile,
} from "./dock";

export {
  useDockPreferences,
  dockFloat,
  type DockSources,
  type FloatDrag,
  type PanelDrag,
  dockPreferencesScope,
  useRevealDockWidget,
} from "./dock-runtime";

export { groupsOf, removeStaticPanel, type DockGroup } from "./dock-frames";

export { preferredDockAfterEdit, visibleDockModel } from "./dock-geometry";
export { measureDockArea } from "./brand";

export type { DockSnapshot } from "./widget-layout";
export { addQuote, makeQuote, quotePreview, type Quote } from "./quote";
export { floatDrag, type ClipboardResult } from "./float-drag";
export {
  idleContextPicker,
  nextPickerPreview,
  quoteTargetScope,
  type ContextAttrName,
  type ContextPickerControl,
  type ContextPickerHandlers,
  type ContextPickerSetter,
  type ContextPickerSnapshot,
  type ContextScopeHit,
  type InspectorScene,
  type QuoteBusMessage,
  type QuoteRequestHooks,
  type QuoteTarget,
} from "./quote-target";
export { spotlightScrollDelta, type CanvasSegment } from "./inspector-geometry";
export {
  contextTools,
  type ContextScopeData,
  type ContextScopeKind,
  type InspectorPoint,
} from "./context-scope";
export { floatTools } from "./floating-chat";
export type { ResizeEdge } from "./floating-resize";
export {
  referenceTimestampScope,
  useReferenceTimestamp,
} from "./reference-time";
