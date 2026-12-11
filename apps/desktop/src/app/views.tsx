import { useQueryClient } from "@tanstack/react-query";
import type { ReactElement } from "react";
import { AboutSection } from "../features/about";
import { BriefingCard } from "../features/briefing";
import { useDashboardResearch } from "../features/research";
import { PortfolioOverview } from "../features/portfolio";
import { useKeyEntry } from "../features/onboarding";
import { SettingsScreen } from "../features/settings";
import { RiskEditors } from "../features/settings-risk";
import { StatusScreen } from "../features/status";
import { UpdateCard } from "../features/updates";
import {
  useHomeBriefing,
  useHomeJournal,
  useHomeSignals,
} from "./dashboard-widgets";
import { Card, EmptyState, Page, Skeleton, Stack } from "../shared/ds";
import { coreJobRuns, coreUpdateClient, getDataStatus } from "../shared/ipc";
import {
  dockPreferencesScope,
  type DockSources,
  useDockPreferences,
  queryKeys,
  text,
} from "../shared/lib";
import {
  detach,
  useDashboardDockPreferences,
  useDockPersistence,
  showDockMenu,
  applyDockAction,
  dragFloatGroup,
  dragDockPanel,
  useSignalDockRequests,
} from "../shared/platform";
import {
  useNavigate,
  useInstrumentSelection,
  useSources,
  useSettingsOrigin,
  useSystemSettings,
  useTelemetryOverlay,
} from "./context";
import { SettingsSections } from "./settings";
import { describeIpcFailure, useAppVersion } from "./query";

export const LatestBriefingView = (): ReactElement => {
  const sources = useSources();
  const go = useNavigate();
  const open = useInstrumentSelection();
  const headerOverlay = useTelemetryOverlay();
  return (
    <Page title={text("nav.briefing", "ko")} headerOverlay={headerOverlay}>
      <BriefingCard
        load={sources.briefings}
        jobs={coreJobRuns}
        onOpenHistory={(): void => {
          go("/briefings");
        }}
        onOpenInstrument={open}
      />
    </Page>
  );
};

const StartupNotice = (props: {
  readonly view: Exclude<ReturnType<typeof useAppVersion>, { status: "ready" }>;
  readonly retry: () => void;
}): ReactElement =>
  props.view.status === "loading" ? (
    <Card title={text("app.loading", "ko")}>
      <Skeleton variant="text" />
    </Card>
  ) : (
    <EmptyState
      title={text("app.errorTitle", "ko")}
      action={{ label: text("app.retry", "ko"), onPress: props.retry }}
    >
      {describeIpcFailure(props.view.failure)}
    </EmptyState>
  );

const DockPreferences = dockPreferencesScope.Context;

const DashboardView = ({
  preferences,
}: {
  readonly preferences: DockSources;
}): ReactElement => {
  const go = useNavigate();
  const sources = useSources();
  const open = useInstrumentSelection();
  const headerOverlay = useTelemetryOverlay();
  const briefing = useHomeBriefing();
  const signals = useHomeSignals();
  const journal = useHomeJournal();
  const research = useDashboardResearch(open);
  const view = useAppVersion();
  const dock = useDockPreferences(preferences, {
    menu: showDockMenu,
    dispatch: applyDockAction,
    floatDrag: dragFloatGroup,
    panelDrag: dragDockPanel,
  });
  useDockPersistence(dock.model, dock.save);
  useSignalDockRequests(dock.model === undefined ? undefined : dock.show);
  const queryClient = useQueryClient();
  const retry = (): void => {
    detach({
      kind: "invalidate-queries",
      client: queryClient,
      keys: [queryKeys.appVersion],
    });
  };
  return (
    <DockPreferences value={dock}>
      <PortfolioOverview
        sources={sources}
        headerOverlay={headerOverlay}
        startup={
          view.status === "ready" ? undefined : (
            <StartupNotice view={view} retry={retry} />
          )
        }
        onOpenInstrument={open}
        onOpenTransactions={(): void => {
          go("/transactions");
        }}
        reports={{
          holdings: research("holdings"),
          candidates: research("candidates"),
          economy: research("economy"),
        }}
        signals={signals}
        briefing={briefing}
        journal={journal}
      />
    </DockPreferences>
  );
};
export const HomeView = (): ReactElement => {
  const preferences = useDashboardDockPreferences();
  return <DashboardView key={preferences.profile} preferences={preferences} />;
};

export const SettingsRouteView = (): ReactElement => {
  const go = useNavigate();
  const sources = useSources();
  const system = useSystemSettings();
  const origin = useSettingsOrigin();
  const tossEntry = useKeyEntry();
  return (
    <SettingsScreen
      tossEntry={tossEntry}
      backTarget={origin === "/" ? "home" : "previous"}
      onBack={(): void => {
        go(origin);
      }}
      onOpenStatus={(): void => {
        go("/settings/status");
      }}
      summaryScope={system === "shown" ? "status-only" : "all"}
      advanced={[
        ...(system === "shown" ? [<SettingsSections key="sections" />] : []),
        <RiskEditors key="risk-editors" sources={sources} />,
      ]}
      system={
        <Stack key="system" gap="space-8">
          {[
            <UpdateCard key="updates" client={coreUpdateClient} />,
            <AboutSection key="about" />,
          ]}
        </Stack>
      }
    />
  );
};

export const StatusView = (): ReactElement => {
  const go = useNavigate();
  const sources = useSources();
  const headerOverlay = useTelemetryOverlay();
  return (
    <StatusScreen
      load={sources.status}
      loadData={getDataStatus}
      jobs={coreJobRuns}
      headerOverlay={headerOverlay}
      onBack={(): void => {
        go("/settings");
      }}
    />
  );
};
