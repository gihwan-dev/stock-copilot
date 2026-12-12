export type AppRoutePath =
  | "/"
  | "/briefing"
  | "/chat"
  | "/orders"
  | "/transactions"
  | "/briefings"
  | "/settings"
  | "/settings/status";

export const queryKeys = {
  appVersion: ["app-version"] as const,
  chatSessions: ["chat-history", "directory"] as const,
  chatSelection: ["chat-history", "selection"] as const,
  chatHistory: ["chat-history"] as const,
  chatResume: ["chat-resume"] as const,
  portfolio: ["portfolio"] as const,
  allocation: ["allocation"] as const,
  orders: ["orders"] as const,
  transactions: ["transactions"] as const,
  settings: ["settings"] as const,
  selfCheck: ["self-check"] as const,
  status: ["status"] as const,
  signals: ["signals"] as const,
  scorecard: ["scorecard"] as const,
  importantDisclosures: ["important-disclosures"] as const,
  ruleScorecard: ["rule-scorecard"] as const,
  instruments: ["instruments"] as const,
  briefings: ["briefings"] as const,
  dashboardResearch: ["dashboard-research"] as const,
  thesis: ["thesis"] as const,
  weeklyReview: ["weekly-review"] as const,
  journal: ["journal"] as const,
  journalDraft: ["journal-draft"] as const,
  journalFolder: ["journal-folder"] as const,
  liveTelemetry: ["live-telemetry"] as const,
} as const;

export const screenKeys = {
  portfolio: [...queryKeys.portfolio, "view"] as const,
  allocation: [...queryKeys.allocation, "view"] as const,
  holdingStops: [...queryKeys.portfolio, "stops"] as const,
  orders: [...queryKeys.orders, "view"] as const,
  transactions: [...queryKeys.transactions, "view"] as const,
  selfCheck: [...queryKeys.selfCheck, "view"] as const,
  status: [...queryKeys.status, "view"] as const,
  signals: [...queryKeys.signals, "view"] as const,
  scorecard: [...queryKeys.scorecard, "view"] as const,
  importantDisclosures: [...queryKeys.importantDisclosures, "view"] as const,
  ruleScorecard: [...queryKeys.ruleScorecard, "view"] as const,
  instruments: [...queryKeys.instruments, "view"] as const,
  briefings: [...queryKeys.briefings, "view"] as const,
  weeklyReview: [...queryKeys.weeklyReview, "view"] as const,
  journal: [...queryKeys.journal, "view"] as const,
} as const;

export const settingsKeys = {
  ai: [...queryKeys.settings, "ai"] as const,
  scheduledJobs: [...queryKeys.settings, "scheduled-jobs"] as const,
  news: [...queryKeys.settings, "news"] as const,
  principles: [...queryKeys.settings, "principles"] as const,
} as const;

export type AppQueryKey = (typeof queryKeys)[keyof typeof queryKeys];

export const coreInvalidationPlans = {
  all: { scope: "all" },
  settings: {
    scope: "keys",
    keys: [queryKeys.settings, queryKeys.allocation, queryKeys.selfCheck],
  },
  portfolio: {
    scope: "keys",
    keys: [
      queryKeys.portfolio,
      queryKeys.allocation,
      queryKeys.importantDisclosures,
      queryKeys.dashboardResearch,
      queryKeys.liveTelemetry,
    ],
  },
  transactions: {
    scope: "keys",
    keys: [
      queryKeys.transactions,
      queryKeys.orders,
      queryKeys.status,
      queryKeys.portfolio,
      queryKeys.allocation,
      queryKeys.liveTelemetry,
    ],
  },
  status: {
    scope: "keys",
    keys: [
      queryKeys.selfCheck,
      queryKeys.status,
      queryKeys.settings,
      queryKeys.liveTelemetry,
    ],
  },
  jobs: {
    scope: "keys",
    keys: [
      queryKeys.status,
      queryKeys.weeklyReview,
      queryKeys.briefings,
      queryKeys.dashboardResearch,
      queryKeys.liveTelemetry,
    ],
  },
  activity: {
    scope: "keys",
    keys: [
      queryKeys.importantDisclosures,
      queryKeys.orders,
      queryKeys.status,
      queryKeys.liveTelemetry,
    ],
  },
  briefing: {
    scope: "keys",
    keys: [
      queryKeys.briefings,
      queryKeys.dashboardResearch,
      queryKeys.liveTelemetry,
    ],
  },
  navigation: { scope: "keys", keys: [] },
} as const;
