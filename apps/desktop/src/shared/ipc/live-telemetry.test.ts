import { afterEach, beforeEach, expect, test } from "vitest";
import { settleDataStatus } from "./data-status-call";
import { settleImportantDisclosures } from "./disclosures-schema";
import { settleHoldingStops } from "./holding-stops-schema";
import { settleInstruments } from "./instruments-schema";
import { getLiveTelemetry } from "./live-telemetry";
import { settleAllocation, settlePortfolio } from "./portfolio-schema";
import { settleRuleScorecard } from "./rule-scorecard-schema";
import { wire } from "./schema";
import { settleScorecard } from "./scorecard-schema";
import { settleSignals } from "./signals-schema";
import { settleStatus } from "./status-schema";
import { installCommandWindow, resetCommands } from "./testing/fakes";
import { mockCommands } from "./testing/mockBindings";
import { responses } from "./testing/responses";
import { settleWeeklyReview } from "./weekly-review-schema";

beforeEach(installCommandWindow);
afterEach(resetCommands);

const stamp = "2026-04-20T09:15:00+09:00";

const sampleTelemetry = {
  server_now: stamp,
  market_link: "stream-connected",
  kr_market: "open",
  us_market: "closed",
  last_checked_at: "2026-04-20T09:14:30+09:00",
  active_tasks: [{ kind: "estimate", detail: "005930" }],
  channels: [
    {
      id: "toss-quote",
      transport: "socket",
      health: "live",
      last_received_at: "2026-04-20T09:14:58+09:00",
    },
    {
      id: "account-sync",
      transport: "scheduled",
      health: "idle",
      last_received_at: "2026-04-20T08:25:00+09:00",
      next_check_at: "2026-04-21T08:20:00+09:00",
    },
    {
      id: "exchange-rate",
      transport: "polling",
      health: "idle",
      last_received_at: "2026-04-20T09:00:00+09:00",
    },
    { id: "disclosures-news", transport: "polling", health: "idle" },
    { id: "fundamentals-macro", transport: "on-demand", health: "active" },
    { id: "ai-jobs", transport: "scheduled", health: "idle" },
  ],
} as const;

test("getLiveTelemetry parses all six channels and active tasks", async () => {
  mockCommands({
    getDataStatus: (args) => {
      expect(args).toStrictEqual({ request: { scope: "telemetry" } });
      return {
        jobs: [],
        checked_at: stamp,
        telemetry: {
          ...sampleTelemetry,
          active_tasks: [...sampleTelemetry.active_tasks],
          channels: [...sampleTelemetry.channels],
        },
      };
    },
  });
  const result = await getLiveTelemetry();
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.serverNow).toBe(stamp);
  expect(result.value.marketLink).toBe("stream-connected");
  expect(result.value.krMarket).toBe("open");
  expect(result.value.usMarket).toBe("closed");
  expect(result.value.lastCheckedAt).toBe("2026-04-20T09:14:30+09:00");
  expect(result.value.activeTasks).toStrictEqual([
    { kind: "estimate", detail: "005930" },
  ]);
  expect(result.value.channels.map((ch) => ch.id)).toStrictEqual([
    "toss-quote",
    "account-sync",
    "exchange-rate",
    "disclosures-news",
    "fundamentals-macro",
    "ai-jobs",
  ]);
  expect(result.value.channels[1]?.nextCheckAt).toBe(
    "2026-04-21T08:20:00+09:00",
  );
});

test("getLiveTelemetry rejects missing telemetry or invalid server timestamp", async () => {
  mockCommands({ getDataStatus: () => ({ jobs: [] }) });
  expect((await getLiveTelemetry()).kind).toBe("err");
  mockCommands({
    getDataStatus: () => ({
      jobs: [],
      telemetry: {
        ...sampleTelemetry,
        server_now: "not-a-timestamp",
        active_tasks: [...sampleTelemetry.active_tasks],
        channels: [...sampleTelemetry.channels],
      },
    }),
  });
  expect((await getLiveTelemetry()).kind).toBe("err");
});

test("portfolio, allocation, instruments, and holding stops parse timestamps", () => {
  const portfolio = settlePortfolio({
    status: "ok",
    data: wire(responses.getPortfolio),
  });
  expect(portfolio).toMatchObject({ kind: "ok" });
  if (portfolio.kind === "ok") {
    expect(portfolio.value.holdings[0]?.observedAt).toBe(
      "2026-11-25T09:00:00+09:00",
    );
  }

  const allocation = settleAllocation({
    status: "ok",
    data: wire(responses.getAllocation),
  });
  expect(allocation).toMatchObject({ kind: "ok" });
  if (allocation.kind === "ok") {
    expect(allocation.value.recordedAt).toBe("2026-11-25T09:00:00+09:00");
  }

  const instruments = settleInstruments({
    status: "ok",
    data: wire(responses.getInstruments),
  });
  expect(instruments).toMatchObject({ kind: "ok" });
  if (instruments.kind === "ok") {
    expect(instruments.value.asOf).toBe("2026-11-25T10:00:00+09:00");
    expect(instruments.value.rows[0]?.quotedAt).toBe(
      "2026-11-25T10:00:00+09:00",
    );
  }

  const stops = settleHoldingStops({
    status: "ok",
    data: wire({ ...responses.getHoldingStops, checked_at: stamp }),
  });
  expect(stops).toMatchObject({ kind: "ok", value: { checkedAt: stamp } });
});

test("signals, scorecards, and disclosures parse optional timestamps", () => {
  expect(
    settleSignals({
      status: "ok",
      data: wire({ ...responses.getSignals, evaluated_at: stamp }),
    }),
  ).toMatchObject({ kind: "ok", value: { evaluatedAt: stamp } });

  expect(
    settleScorecard({
      status: "ok",
      data: wire({ ...responses.getScorecard, as_of: stamp }),
    }),
  ).toMatchObject({ kind: "ok", value: { asOf: stamp } });

  expect(
    settleRuleScorecard({
      status: "ok",
      data: wire({ ...responses.getRuleSignalScorecard, as_of: stamp }),
    }),
  ).toMatchObject({ kind: "ok", value: { asOf: stamp } });

  expect(
    settleImportantDisclosures({
      status: "ok",
      data: wire({ ...responses.getImportantDisclosures, checked_at: stamp }),
    }),
  ).toMatchObject({ kind: "ok", value: { checkedAt: stamp } });
});

test("weekly review, status, and data status parse optional timestamps", () => {
  expect(
    settleWeeklyReview({
      status: "ok",
      data: wire({
        status: "ready",
        card: {
          week: "2026-W16",
          findings_status: "checked",
          findings: [],
          scorecard: "refreshed",
          narrative_status: "written",
          narrative: "summary",
          checked_at: stamp,
        },
      }),
    }),
  ).toMatchObject({
    kind: "ok",
    value: { status: "ready", card: { checkedAt: stamp } },
  });

  expect(
    settleStatus({
      status: "ok",
      data: wire({ ...responses.getStatus, checked_at: stamp }),
    }),
  ).toMatchObject({ kind: "ok", value: { checkedAt: stamp } });

  expect(
    settleDataStatus({
      status: "ok",
      data: wire({ ...responses.getDataStatus, checked_at: stamp }),
    }),
  ).toMatchObject({ kind: "ok", value: { checkedAt: stamp } });
});
