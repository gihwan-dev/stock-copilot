import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { parseEntityId, type EntityId } from "../lib";
import { coreEstimateRuns, estimateRefreshMs } from "./estimate-runs";
import { manualRunAction, manualRunPhase, runRequestState } from "./manual-run";
import {
  answerJobCommandsMalformed,
  installCommandWindow,
  resetCommands,
} from "./testing/fakes";
import { mockCommands } from "./testing/mockBindings";
import { responses } from "./testing/responses";

beforeEach(installCommandWindow);
afterEach(resetCommands);

const instrument = (symbol: "005930" | "AAPL"): EntityId => {
  const parsed = parseEntityId(symbol);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

test("the recorded estimate activity keeps one state per instrument", async () => {
  mockCommands({
    getEstimateActivity: () => ({
      instruments: [...responses.getEstimateActivity.instruments],
      manual_run: responses.getEstimateActivity.manual_run,
    }),
  });
  await expect(coreEstimateRuns.load()).resolves.toStrictEqual({
    kind: "ok",
    value: {
      instruments: [
        { instrument: "000660", activity: "running" },
        { instrument: "005930", activity: "updated" },
        { instrument: "AAPL", activity: "queued" },
        { instrument: "MSFT", activity: "failed" },
        { instrument: "NVDA", activity: "skipped" },
      ],
      manualRun: "available",
    },
  });
});

test("an estimate activity reply of another shape is refused", async () => {
  answerJobCommandsMalformed("unknown-outcome");
  await expect(coreEstimateRuns.load()).resolves.toStrictEqual({
    kind: "err",
    error: { kind: "invalid-response" },
  });
});

test("an estimate activity row without a symbol is refused", async () => {
  mockCommands({
    getEstimateActivity: () => ({
      instruments: [{ symbol: "", activity: "running" }],
      manual_run: "available",
    }),
  });
  await expect(coreEstimateRuns.load()).resolves.toStrictEqual({
    kind: "err",
    error: { kind: "invalid-response" },
  });
});

test("a single instrument run sends its symbol and returns the receipt", async () => {
  const handler = vi.fn(() => responses.runInstrumentEstimate);
  mockCommands({ runInstrumentEstimate: handler });
  await expect(
    coreEstimateRuns.run(instrument("005930")),
  ).resolves.toStrictEqual({
    kind: "ok",
    value: { instrument: "005930", outcome: "accepted" },
  });
  expect(handler).toHaveBeenCalledWith({ request: { symbol: "005930" } });
});

test("a cancel sends its symbol and returns the receipt", async () => {
  const handler = vi.fn(() => responses.cancelInstrumentEstimate);
  mockCommands({ cancelInstrumentEstimate: handler });
  await expect(
    coreEstimateRuns.cancel(instrument("005930")),
  ).resolves.toStrictEqual({
    kind: "ok",
    value: { instrument: "005930", outcome: "cancelled" },
  });
  expect(handler).toHaveBeenCalledWith({ request: { symbol: "005930" } });
});

test("unknown run and cancel outcomes are refused", async () => {
  answerJobCommandsMalformed("unknown-outcome");
  const refused = { kind: "err", error: { kind: "invalid-response" } };
  await expect(
    coreEstimateRuns.run(instrument("005930")),
  ).resolves.toStrictEqual(refused);
  await expect(
    coreEstimateRuns.cancel(instrument("005930")),
  ).resolves.toStrictEqual(refused);
});

test("estimate activity is polled only while an instrument is queued or running", () => {
  const reply = (
    activity: "queued" | "running" | "waiting-limit" | "failed",
  ): Parameters<typeof estimateRefreshMs>[0] => ({
    kind: "ok",
    value: {
      instruments: [{ instrument: instrument("AAPL"), activity }],
      manualRun: "available",
    },
  });
  expect(estimateRefreshMs(reply("queued"))).toBe(3000);
  expect(estimateRefreshMs(reply("running"))).toBe(3000);
  expect(estimateRefreshMs(reply("waiting-limit"))).toBe(0);
  expect(estimateRefreshMs(reply("failed"))).toBe(0);
  expect(estimateRefreshMs(undefined)).toBe(0);
  expect(
    estimateRefreshMs({ kind: "err", error: { kind: "invalid-response" } }),
  ).toBe(0);
});

test("a request state only shows while the job itself is idle", () => {
  expect(manualRunPhase("idle", "none")).toBe("idle");
  expect(manualRunPhase("idle", "pending")).toBe("requesting");
  expect(manualRunPhase("idle", "failed")).toBe("request-failed");
  expect(manualRunPhase("running", "failed")).toBe("running");
  expect(manualRunPhase("waiting-limit", "pending")).toBe("waiting-limit");
});

test.each([
  ["idle" as const, "run" as const],
  ["request-failed" as const, "run" as const],
  ["updated" as const, "run" as const],
  ["skipped" as const, "run" as const],
  ["failed" as const, "run" as const],
  ["waiting-busy" as const, "cancel" as const],
  ["waiting-limit" as const, "cancel" as const],
  ["waiting-unavailable" as const, "cancel" as const],
  ["queued" as const, "busy" as const],
  ["running" as const, "busy" as const],
  ["requesting" as const, "busy" as const],
])("the %s phase offers %s", (phase, action) => {
  expect(manualRunAction(phase)).toBe(action);
});

test("a request state belongs only to the target it was sent for", () => {
  const failure = {
    kind: "err",
    error: { kind: "invalid-response" },
  } as const;
  const sent = { variables: "a", data: undefined } as const;
  expect(runRequestState({ ...sent, status: "pending" }, "a")).toBe("pending");
  expect(runRequestState({ ...sent, status: "pending" }, "b")).toBe("none");
  expect(runRequestState({ ...sent, status: "error" }, "a")).toBe("failed");
  expect(
    runRequestState({ variables: "a", status: "success", data: failure }, "a"),
  ).toBe("failed");
  expect(
    runRequestState(
      { variables: "a", status: "success", data: { kind: "ok", value: 1 } },
      "a",
    ),
  ).toBe("none");
  expect(
    runRequestState(
      { variables: undefined, status: "idle", data: undefined },
      "a",
    ),
  ).toBe("none");
});
