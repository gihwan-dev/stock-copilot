import type { ReactElement } from "react";
import type { TabNode, WorkspaceModel } from "react-resizable-panels";
import type { FreeText, UiText } from "./brand";

export type DockWidgetLoading = {
  readonly phase: "idle" | "fetching";
  readonly label: UiText;
  readonly progress?: FreeText;
};
export type DockLoadingReveal = "hidden" | "fresh" | "settled";
export const dockLoadingPace = { revealMs: 400, holdMs: 600 } as const;
export const revealedDockLoading = (
  reveal: DockLoadingReveal,
  phase: DockWidgetLoading["phase"],
): DockWidgetLoading["phase"] =>
  reveal === "fresh" || (reveal === "settled" && phase === "fetching")
    ? "fetching"
    : "idle";
export type DockWidgetSlot = {
  readonly content: ReactElement;
  readonly loading: DockWidgetLoading;
  readonly meta?: ReactElement | undefined;
};

export const dockPanels = [
  "overview",
  "positions",
  "briefing",
  "signals",
  "allocation",
  "holdings",
  "candidates",
  "economy",
  "journal",
] as const;

export type DockPanel = NonNullable<ReturnType<typeof dockPanels.at>>;
export type DockProfile =
  "compact" | "summary-row" | "two-columns" | "three-columns";
export type DockModel = Readonly<WorkspaceModel<DockPanel>>;
export const dockProfileQueries = [
  ["three-columns", "(min-width: 140rem)"],
  ["two-columns", "(min-width: 100rem)"],
  ["summary-row", "(min-width: 80rem)"],
] as const;

export const dockTab = (panel: DockPanel): TabNode<DockPanel> => ({
  id: panel,
  data: panel,
});
