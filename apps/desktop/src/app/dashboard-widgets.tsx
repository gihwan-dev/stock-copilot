import { useIsFetching } from "@tanstack/react-query";
import { ContextScope } from "../features/chat";
import { ImportantDisclosureCards } from "../features/disclosures";
import { ScorecardPanel } from "../features/scorecard";
import { SignalCards, signalText } from "../features/signal";
import {
  BriefingCard,
  briefingText,
  useBriefingActivity,
} from "../features/briefing";
import {
  WeeklyReviewCard,
  useWeeklyReviewActivity,
} from "../features/weekly-review";
import { coreJobRuns } from "../shared/ipc";
import { screenKeys, text, type DockWidgetSlot } from "../shared/lib";
import { useNavigate, useSources, useInstrumentSelection } from "./context";

export const useHomeBriefing = (): DockWidgetSlot => {
  const activity = useBriefingActivity(coreJobRuns.load, "observe")("any");
  const weekly = useWeeklyReviewActivity();
  const briefings = useIsFetching({ queryKey: screenKeys.briefings });
  const disclosures = useIsFetching({
    queryKey: screenKeys.importantDisclosures,
  });
  const reviews = useIsFetching({ queryKey: screenKeys.weeklyReview });
  const go = useNavigate();
  const sources = useSources();
  const open = useInstrumentSelection();
  return {
    loading: {
      phase:
        activity === "updating" ||
        weekly === "running" ||
        briefings + disclosures + reviews > 0
          ? "fetching"
          : "idle",
      label: briefingText(
        activity === "updating" ? "updating" : "refreshing",
        "ko",
      ),
    },
    content: (
      <ContextScope
        gap="space-4"
        label={text("nav.briefing", "ko")}
        kind="frame"
      >
        <BriefingCard
          presentation="dock-summary"
          load={sources.briefings}
          jobs={coreJobRuns}
          onOpenHistory={(): void => {
            go("/briefing");
          }}
        />
        <ImportantDisclosureCards
          load={sources.importantDisclosures}
          onOpenInstrument={open}
        />
        <WeeklyReviewCard load={sources.weeklyReview} onOpenInstrument={open} />
      </ContextScope>
    ),
  };
};

export const useHomeSignals = (): DockWidgetSlot => {
  const signals = useIsFetching({ queryKey: screenKeys.signals });
  const scores = useIsFetching({ queryKey: screenKeys.scorecard });
  const rules = useIsFetching({ queryKey: screenKeys.ruleScorecard });
  const go = useNavigate();
  const sources = useSources();
  return {
    loading: {
      phase: signals + scores + rules > 0 ? "fetching" : "idle",
      label: signalText("refreshing", "ko"),
    },
    content: (
      <SignalCards
        sources={sources}
        onOpenOrders={(): void => {
          go("/orders");
        }}
        footer={
          <ScorecardPanel
            load={sources.scorecard}
            ruleLoad={sources.ruleScorecard}
            ruleExport={sources.exportRuleSignals}
          />
        }
      />
    ),
  };
};
