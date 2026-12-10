import type { DockWidgetSlot } from "../../../shared/lib";
import { portfolioText, type PortfolioMessageKey } from "../messages";
import {
  usePerformanceActivity,
  type PerformanceActivity,
} from "../model/performance";
import type { RefetchPhase } from "../model/portfolio";

const labels = {
  idle: "refreshingAccount",
  fetching: "refreshingPerformance",
  calculating: "performanceCalculatingShort",
} as const satisfies Readonly<Record<PerformanceActivity, PortfolioMessageKey>>;

export const useOverviewLoading = (
  account: RefetchPhase,
): DockWidgetSlot["loading"] => {
  const performance = usePerformanceActivity();
  return account === "idle" && performance !== "idle"
    ? { phase: "fetching", label: portfolioText(labels[performance], "ko") }
    : { phase: account, label: portfolioText("refreshingAccount", "ko") };
};
