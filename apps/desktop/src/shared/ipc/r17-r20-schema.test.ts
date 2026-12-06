import { expect, test } from "vitest";
import { wire } from "./schema";
import { settleSignals } from "./signals-schema";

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
  metCount: "5",
  shortfallPct: "1.8",
  stopLine: null,
  stopMarginPct: null,
  cappedProbability: "70",
  capFlag: "capped_seventy",
  deltaVsBasePp: "42",
  naturalHitsPerHundred: "70",
  sampleReadiness: "mature",
  headlineSummary: "5 of 6 buy conditions met",
  counterargumentFirst: "Not an active buy signal yet; chase risk remains.",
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
