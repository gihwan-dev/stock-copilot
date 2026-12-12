import {
  getDashboardResearch,
  getJournal,
  type AllocationRow,
  type AllocationView,
  type BriefingsView,
  type JournalView,
  type PortfolioView,
  type ResearchSection,
  type ScreenSources,
  type SignalsView,
} from "../shared/ipc";
import {
  makeQuote,
  parseFreeText,
  text,
  type DockPanel,
  type EntityId,
  type FreeText,
  type Quote,
  type Ticker,
  type Timestamp,
  type UiText,
} from "../shared/lib";
import { appText } from "./messages";

type Part = FreeText | UiText | Ticker | EntityId | Timestamp;
type Lines = readonly FreeText[];
type ResearchPanel = "holdings" | "candidates" | "economy";
type OwnPanel = ResearchPanel | "journal";

const line = (parts: readonly (Part | undefined)[]): Lines => {
  const parsed = parseFreeText(
    parts.filter((part) => part !== undefined).join(" | "),
  );
  return parsed.kind === "ok" && parsed.value !== "" ? [parsed.value] : [];
};

const pair = (label: UiText, value: Part): FreeText | undefined => {
  const parsed = parseFreeText(`${label}: ${value}`);
  return parsed.kind === "ok" ? parsed.value : undefined;
};

const portfolioLines = (
  view: PortfolioView,
  detail: "overview" | "positions",
): Lines => [
  ...(detail === "overview"
    ? line([
        pair(appText("frame.asOf", "ko"), view.recordedAt),
        appText(`frame.connection.${view.connection}`, "ko"),
      ])
    : []),
  ...view.holdings.flatMap((holding) =>
    line([
      pair(appText("frame.holding", "ko"), holding.ticker),
      holding.name,
      holding.trading === "suspended"
        ? appText("frame.suspended", "ko")
        : undefined,
    ]),
  ),
];

const allocationRow = (label: UiText, item: AllocationRow): Lines =>
  line([
    pair(label, item.label),
    item.level === "warning" || item.level === "over-cap"
      ? appText(`frame.level.${item.level}`, "ko")
      : undefined,
  ]);

const allocationLines = (view: AllocationView): Lines => [
  ...line([
    appText(
      view.concentration === "concentrated"
        ? "frame.concentrated"
        : "frame.balanced",
      "ko",
    ),
  ]),
  ...view.instruments.flatMap((item) =>
    allocationRow(appText("frame.instrument", "ko"), item),
  ),
  ...view.sectors.flatMap((item) =>
    allocationRow(appText("frame.sector", "ko"), item),
  ),
];

const signalLines = (view: SignalsView): Lines =>
  view.cards.flatMap((card) => [
    ...line([
      pair(appText("frame.symbol", "ko"), card.ticker),
      card.name,
      appText(card.direction === "buy" ? "frame.buy" : "frame.sell", "ko"),
      pair(appText("frame.signalId", "ko"), card.id),
    ]),
    ...line([pair(appText("frame.rationale", "ko"), card.rationale)]),
    ...line([pair(appText("frame.counter", "ko"), card.counterargument)]),
  ]);

const briefingLines = (view: BriefingsView): Lines => {
  const latest = view.latest;
  if (latest === undefined) return [];
  return [
    ...line([
      pair(appText("frame.briefingId", "ko"), latest.id),
      appText(`frame.briefing.${latest.kind}`, "ko"),
      pair(appText("frame.finishedAt", "ko"), latest.finishedAt),
    ]),
    ...line([
      latest.outcome.kind === "completed"
        ? latest.outcome.body
        : appText("frame.briefingFailed", "ko"),
    ]),
  ];
};

const researchLines = (section: ResearchSection): Lines => [
  ...(section.asOf === null
    ? []
    : line([pair(appText("frame.asOf", "ko"), section.asOf)])),
  ...section.entries.flatMap((entry) =>
    line([
      entry.symbol === null
        ? undefined
        : pair(appText("frame.symbol", "ko"), entry.symbol),
      entry.displayName ?? undefined,
      entry.body,
    ]),
  ),
];

const journalLines = (view: JournalView): Lines =>
  view.days.flatMap((day) =>
    day.entries.flatMap((entry) => line([entry.writtenAt, entry.text])),
  );

const loaded = async <T>(
  load: () => Promise<
    { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" }
  >,
  lines: (value: T) => Lines,
): Promise<Lines> => {
  const result = await load();
  return result.kind === "ok" ? lines(result.value) : [];
};

const screenLines = (
  sources: ScreenSources,
  panel: Exclude<DockPanel, OwnPanel>,
): Promise<Lines> => {
  switch (panel) {
    case "overview":
    case "positions":
      return loaded(sources.portfolio, (view) => portfolioLines(view, panel));
    case "briefing":
      return loaded(sources.briefings, briefingLines);
    case "signals":
      return loaded(sources.signals, signalLines);
    case "allocation":
      return loaded(sources.allocation, allocationLines);
  }
};

const frameLines = (
  sources: ScreenSources,
  panel: DockPanel,
): Promise<Lines> => {
  if (panel === "holdings" || panel === "candidates" || panel === "economy")
    return loaded(getDashboardResearch, (view) => researchLines(view[panel]));
  return panel === "journal"
    ? loaded(getJournal, journalLines)
    : screenLines(sources, panel);
};

export const frameQuote = async (
  sources: ScreenSources,
  panel: DockPanel,
): Promise<Quote | undefined> => {
  const lines = await frameLines(sources, panel);
  const body = parseFreeText(
    lines.length === 0 ? appText("frame.empty", "ko") : lines.join("\n"),
  );
  const source = parseFreeText(
    `${text("nav.dashboard", "ko")} › ${appText(`frame.${panel}`, "ko")}`,
  );
  return body.kind === "ok" && source.kind === "ok"
    ? makeQuote(source.value, body.value)
    : undefined;
};
