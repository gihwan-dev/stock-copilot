import { afterEach, beforeEach, expect, test } from "vitest";
import { wire } from "./schema";
import { settleSignals } from "./signals-schema";
import { getDashboardResearch } from "./dashboard-research";
import { installCommandWindow, resetCommands } from "./testing/fakes";
import { mockCommands } from "./testing/mockBindings";

beforeEach(installCommandWindow);
afterEach(resetCommands);

const watchItem = {
  symbol: "005930",
  name: "Samsung Electronics",
  origin: "watchlist",
  direction: "buy",
  watchState: "near_threshold",
  market: "open",
  price: { amount: "72500", currency: "KRW" },
  metConditions: [
    "close_above_long_average",
    "short_average_above_long",
    "near_year_high",
    "index_outperformance",
    "no_risk_disclosure",
  ],
  metCount: 5,
  shortfallPct: "1.8",
  stopLine: null,
  stopMarginPct: null,
  cappedProbability: "70",
  capFlag: "capped_seventy",
  deltaVsBasePp: "42",
  naturalHitsPerHundred: 70,
  sampleReadiness: "mature",
  aiCounterargument: null,
};

test("settleSignals omits watchCards when empty and parses watchCards when present", () => {
  const empty = settleSignals({ status: "ok", data: wire({ cards: [] }) });
  expect(empty).toStrictEqual({ kind: "ok", value: { cards: [] } });

  const withWatch = settleSignals({
    status: "ok",
    data: wire({ cards: [], watchCards: [watchItem] }),
  });
  expect(withWatch.kind).toBe("ok");
  if (withWatch.kind !== "ok") return;
  const [first] = withWatch.value.watchCards ?? [];
  expect(first?.watchState).toBe("near_threshold");
  expect(first?.capFlag).toBe("capped_seventy");
  expect(first?.naturalHitsLabel).toBe("70");
});

test("settleSignals rejects unknown watchState values", () => {
  const invalid = settleSignals({
    status: "ok",
    data: wire({
      cards: [],
      watchCards: [{ ...watchItem, watchState: "unknown_state" }],
    }),
  });
  expect(invalid.kind).toBe("err");
});

test("settleSignals rejects the removed server-written watch copy fields", () => {
  const legacy = settleSignals({
    status: "ok",
    data: wire({
      cards: [],
      watchCards: [{ ...watchItem, headlineSummary: "server copy" }],
    }),
  });
  expect(legacy.kind).toBe("err");
});

const plain = {
  status: "empty" as const,
  asOf: null,
  entries: [],
  sources: [],
  notices: [],
  comparisonRows: [],
  layerCards: [],
};

test("dashboard research keeps missing data rows and macro states without inventing scores", async () => {
  mockCommands({
    getDashboardResearch: () => ({
      holdings: plain,
      economy: {
        ...plain,
        status: "ready" as const,
        notices: ["aiSummaryWithheld" as const],
        layerCards: [
          {
            status: "macroKeyMissing" as const,
            heldCount: 2,
            factors: [],
            metrics: [],
          },
        ],
      },
      candidates: {
        ...plain,
        status: "ready" as const,
        comparisonRows: [
          {
            symbol: "005930",
            displayName: "Samsung Electronics",
            market: "kr" as const,
            role: "held" as const,
            detail: "available" as const,
            data: "keyMissing" as const,
            scores: null,
          },
          {
            symbol: "000660",
            displayName: "SK hynix",
            market: "kr" as const,
            role: "candidate" as const,
            detail: "available" as const,
            data: "scored" as const,
            scores: null,
          },
        ],
      },
    }),
  });
  const result = await getDashboardResearch();
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  const rows = result.value.candidates.comparisonRows ?? [];
  expect(rows.map((row) => [row.data, row.scores])).toStrictEqual([
    ["keyMissing", null],
    ["fetchFailed", null],
  ]);
  expect(result.value.economy.notices).toStrictEqual(["aiSummaryWithheld"]);
  expect(result.value.economy.layerCards?.[0]?.status).toBe("macroKeyMissing");
  expect(result.value.economy.layerCards?.[0]?.factors).toStrictEqual([]);
});

test("dashboard research parses structured reasons and partial/AI notices", async () => {
  mockCommands({
    getDashboardResearch: () => ({
      holdings: {
        ...plain,
        status: "empty" as const,
        reason: "noHoldings" as const,
        notices: ["partialAccountSync" as const],
      },
      candidates: {
        ...plain,
        status: "ready" as const,
        asOf: "2026-12-08T09:00:00+09:00",
        notices: [
          "partialAccountSync" as const,
          "aiSummaryUnavailable" as const,
        ],
        comparisonRows: [
          {
            symbol: "000660",
            displayName: "SK hynix",
            market: "kr" as const,
            role: "candidate" as const,
            detail: "available" as const,
            data: "keyMissing" as const,
            scores: null,
          },
        ],
      },
      economy: {
        ...plain,
        status: "failed" as const,
        reason: "marketDataUnavailable" as const,
      },
    }),
  });
  const parsed = await getDashboardResearch();
  expect(parsed.kind).toBe("ok");
  if (parsed.kind !== "ok") return;
  expect(parsed.value.holdings.reason).toBe("noHoldings");
  expect(parsed.value.holdings.notices).toStrictEqual(["partialAccountSync"]);
  expect(parsed.value.candidates.reason).toBeUndefined();
  expect(parsed.value.candidates.notices).toStrictEqual([
    "partialAccountSync",
    "aiSummaryUnavailable",
  ]);
  expect(parsed.value.economy.reason).toBe("marketDataUnavailable");
});

test("dashboard research parses failure reason variants", async () => {
  mockCommands({
    getDashboardResearch: () => ({
      holdings: {
        ...plain,
        status: "failed" as const,
        reason: "accountSyncPending" as const,
      },
      candidates: {
        ...plain,
        status: "failed" as const,
        reason: "timedOut" as const,
      },
      economy: {
        ...plain,
        status: "failed" as const,
        reason: "aiUnavailable" as const,
      },
    }),
  });
  const failed = await getDashboardResearch();
  expect(failed.kind).toBe("ok");
  if (failed.kind !== "ok") return;
  expect(failed.value.holdings.reason).toBe("accountSyncPending");
  expect(failed.value.candidates.reason).toBe("timedOut");
  expect(failed.value.economy.reason).toBe("aiUnavailable");
});
