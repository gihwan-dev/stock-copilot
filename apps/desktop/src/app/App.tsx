import { AppearanceSettingsProvider } from "../features/settings";
import { QueryClientProvider, type QueryClient } from "@tanstack/react-query";
import { useState, type ReactElement } from "react";
import { ErrorBoundary, type FallbackProps } from "react-error-boundary";
import { FirstRunGate, OnboardingClientProvider } from "../features/onboarding";
import { AppFrame, AppShell, EmptyState, Page } from "../shared/ds";
import {
  addWatchlist,
  coreSettingsClient,
  getInstrumentDetail,
  getInstruments,
  removeWatchlist,
  getAllocation,
  getImportantDisclosures,
  getHoldingStops,
  exportRuleSignals,
  getBriefings,
  getOrderHistory,
  getPortfolio,
  getRuleScorecard,
  getScorecard,
  getSelfCheck,
  getSignals,
  getStatus,
  getThesis,
  getTransactions,
  getWeeklyReview,
  investorProfile,
  orderSettings,
  pendingScreenSources,
  saveInvestorProfile,
  saveOrderSettings,
  requestOrderApproval,
  skipSignal,
  skipSignalOccurrence,
  type ScreenSources,
  type SettingsClient,
} from "../shared/ipc";
import { text, type AppRoutePath } from "../shared/lib";
import {
  useApprovalRequestMemory,
  useCoreEvent,
  useWidgetPreferences,
} from "../shared/platform";
import { createAppQueryClient } from "./query";
import { AppRouter } from "./router";
import { SettingsClients } from "./settings";

type AppProps = {
  readonly initialPath?: AppRoutePath | undefined;
  readonly queryClient?: QueryClient | undefined;
  readonly sources?: ScreenSources | undefined;
  readonly settingsClient?: SettingsClient | undefined;
  readonly setupClient?: SettingsClient | undefined;
};

const coreScreenSources: ScreenSources = {
  ...pendingScreenSources,
  briefings: getBriefings,
  portfolio: getPortfolio,
  allocation: getAllocation,
  importantDisclosures: getImportantDisclosures,
  holdingStops: getHoldingStops,
  investorProfile,
  orderSettings,
  saveInvestorProfile,
  saveOrderSettings,
  selfCheck: getSelfCheck,
  status: getStatus,
  scorecard: getScorecard,
  ruleScorecard: getRuleScorecard,
  exportRuleSignals,
  orders: getOrderHistory,
  transactions: getTransactions,
  instruments: getInstruments,
  instrumentDetail: getInstrumentDetail,
  addWatchlist,
  removeWatchlist,
  thesis: getThesis,
  signals: getSignals,
  skipSignal,
  skipSignalOccurrence,
  requestOrderApproval,
  weeklyReview: getWeeklyReview,
};

const CoreEventBridge = (): null => {
  useCoreEvent();
  useApprovalRequestMemory();
  return null;
};

const AppErrorFallback = (props: Readonly<FallbackProps>): ReactElement => (
  <AppShell>
    <Page title={text("app.title", "ko")}>
      <EmptyState
        title={text("app.errorTitle", "ko")}
        action={{
          label: text("app.retry", "ko"),
          onPress: (): void => {
            props.resetErrorBoundary();
          },
        }}
      >
        {text("app.errorBody", "ko")}
      </EmptyState>
    </Page>
  </AppShell>
);

const SetupGate = (props: {
  readonly client: SettingsClient | undefined;
  readonly children: ReactElement;
}): ReactElement =>
  props.client === undefined ? (
    props.children
  ) : (
    <OnboardingClientProvider client={props.client}>
      <FirstRunGate>{props.children}</FirstRunGate>
    </OnboardingClientProvider>
  );

export const App = (props: AppProps): ReactElement => {
  const [defaultClient] = useState(createAppQueryClient);
  const client = props.queryClient ?? defaultClient;
  const sources = props.sources ?? coreScreenSources;
  const appearance = useWidgetPreferences();
  return (
    <AppFrame
      widgetGap={appearance.prefs.gap}
      widgetPadding={appearance.prefs.padding}
      widgetRadius={appearance.prefs.radius}
    >
      <AppearanceSettingsProvider appearance={appearance}>
        <ErrorBoundary FallbackComponent={AppErrorFallback}>
          <QueryClientProvider client={client}>
            <CoreEventBridge />
            {props.settingsClient === undefined ? (
              <SetupGate client={props.setupClient}>
                <AppRouter
                  initialPath={props.initialPath}
                  sources={sources}
                  system="hidden"
                />
              </SetupGate>
            ) : (
              <OnboardingClientProvider client={props.settingsClient}>
                <SettingsClients client={props.settingsClient}>
                  <FirstRunGate>
                    <AppRouter
                      initialPath={props.initialPath}
                      sources={sources}
                      system="shown"
                    />
                  </FirstRunGate>
                </SettingsClients>
              </OnboardingClientProvider>
            )}
          </QueryClientProvider>
        </ErrorBoundary>
      </AppearanceSettingsProvider>
    </AppFrame>
  );
};

export const CoreApp = (): ReactElement => (
  <App settingsClient={coreSettingsClient} />
);
