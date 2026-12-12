import { useIsFetching } from "@tanstack/react-query";
import { ContextScope } from "../features/chat";
import { ImportantDisclosureCards } from "../features/disclosures";
import {
  JournalPanel,
  JournalStamp,
  useJournalActivity,
} from "../features/journal";
import { ScorecardPanel } from "../features/scorecard";
import { SignalCards, SignalsStamp } from "../features/signal";
import {
  BriefingCard,
  briefingText,
  useBriefingActivity,
} from "../features/briefing";
import {
  WeeklyReviewCard,
  useWeeklyReviewActivity,
} from "../features/weekly-review";
import { coreJobRuns, journalClient } from "../shared/ipc";
import {
  screenKeys,
  text,
  type DockWidgetSlot,
  type UiText,
} from "../shared/lib";
import { useNavigate, useSources, useInstrumentSelection } from "./context";
import { appText } from "./messages";

type Loading = DockWidgetSlot["loading"];

const firstActive = (
  candidates: readonly (readonly ["yes" | "no", UiText])[],
  fallback: UiText,
): Loading => {
  const active = candidates.find(([state]) => state === "yes");
  return active === undefined
    ? { phase: "idle", label: fallback }
    : { phase: "fetching", label: active[1] };
};

const useBriefingLoading = (): Loading => {
  const activity = useBriefingActivity(coreJobRuns.load, "observe")("any");
  const weekly = useWeeklyReviewActivity();
  const briefings =
    useIsFetching({ queryKey: screenKeys.briefings }) > 0 ? "yes" : "no";
  const disclosures =
    useIsFetching({ queryKey: screenKeys.importantDisclosures }) > 0
      ? "yes"
      : "no";
  const reviews =
    useIsFetching({ queryKey: screenKeys.weeklyReview }) > 0 ? "yes" : "no";
  return firstActive(
    [
      [activity === "updating" ? "yes" : "no", briefingText("updating", "ko")],
      [
        weekly === "running" ? "yes" : "no",
        appText("dock.weeklyRunning", "ko"),
      ],
      [briefings, appText("dock.briefingChecking", "ko")],
      [disclosures, appText("dock.disclosuresChecking", "ko")],
      [reviews, appText("dock.weeklyChecking", "ko")],
    ],
    appText("dock.briefingChecking", "ko"),
  );
};

export const useHomeBriefing = (): DockWidgetSlot => {
  const go = useNavigate();
  const sources = useSources();
  const open = useInstrumentSelection();
  return {
    loading: useBriefingLoading(),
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

const useSignalsLoading = (): Loading => {
  const signals =
    useIsFetching({ queryKey: screenKeys.signals }) > 0 ? "yes" : "no";
  const scores =
    useIsFetching({ queryKey: screenKeys.scorecard }) > 0 ? "yes" : "no";
  const rules =
    useIsFetching({ queryKey: screenKeys.ruleScorecard }) > 0 ? "yes" : "no";
  return firstActive(
    [
      [signals, appText("dock.signalsChecking", "ko")],
      [scores, appText("dock.scorecardChecking", "ko")],
      [rules, appText("dock.scorecardChecking", "ko")],
    ],
    appText("dock.signalsChecking", "ko"),
  );
};

export const useHomeSignals = (): DockWidgetSlot => {
  const go = useNavigate();
  const sources = useSources();
  return {
    loading: useSignalsLoading(),
    meta: <SignalsStamp sources={sources} />,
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

export const useHomeJournal = (): DockWidgetSlot => {
  const open = useInstrumentSelection();
  return {
    loading: useJournalActivity(),
    meta: <JournalStamp client={journalClient} />,
    content: <JournalPanel client={journalClient} onOpenInstrument={open} />,
  };
};
