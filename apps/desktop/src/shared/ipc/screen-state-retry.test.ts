import { expect, test } from "vitest";
import { coreInvalidationPlans, err, ok, queryKeys, type Result } from "../lib";
import type { IpcFailure } from "./schema";
import { retryRefetchPhase, retryableRefetchMs } from "./screen-state";

type SamplePayload = "ready";

test("retryableRefetchMs retries transient startup failures every 2 seconds and stops on success or permanent error", () => {
  const retryableCases: readonly Result<SamplePayload, IpcFailure>[] = [
    err({ kind: "command", error: { kind: "retryable" } }),
    err({ kind: "timeout" }),
    err({ kind: "framework" }),
  ];
  retryableCases.forEach((reply) => {
    expect(retryableRefetchMs(reply)).toBe(2000);
  });

  const stoppedCases: readonly (
    Result<SamplePayload, IpcFailure> | undefined
  )[] = [
    undefined,
    ok("ready"),
    err({ kind: "command", error: { kind: "no-data" } }),
    err({ kind: "command", error: { kind: "user-fixable" } }),
    err({ kind: "command", error: { kind: "bug" } }),
    err({ kind: "invalid-response" }),
  ];
  stoppedCases.forEach((reply) => {
    expect(retryableRefetchMs(reply)).toBe(0);
  });
});

test("retryRefetchPhase stays idle during ready background reads and shows fetching only while retrying failures", () => {
  const failure: Result<SamplePayload, IpcFailure> = err({ kind: "timeout" });
  expect(retryRefetchPhase("fetching", undefined)).toBe("idle");
  expect(retryRefetchPhase("fetching", ok("ready"))).toBe("idle");
  expect(retryRefetchPhase("idle", ok("ready"))).toBe("idle");
  expect(retryRefetchPhase("idle", failure)).toBe("idle");
  expect(retryRefetchPhase("paused", failure)).toBe("idle");
  expect(retryRefetchPhase("fetching", failure)).toBe("fetching");
});

test("invalidation plans isolate job ticks from briefing and weekly review while preserving research updates", () => {
  expect(coreInvalidationPlans.portfolio.keys).toContain(
    queryKeys.dashboardResearch,
  );
  expect(coreInvalidationPlans.jobs.keys).toContain(
    queryKeys.dashboardResearch,
  );
  expect(coreInvalidationPlans.jobs.keys).toContain(queryKeys.status);
  expect(coreInvalidationPlans.jobs.keys).toContain(queryKeys.liveTelemetry);
  expect(coreInvalidationPlans.jobs.keys).not.toContain(queryKeys.briefings);
  expect(coreInvalidationPlans.jobs.keys).not.toContain(queryKeys.weeklyReview);
  expect(coreInvalidationPlans.briefing.keys).toContain(queryKeys.briefings);
  expect(coreInvalidationPlans.briefing.keys).toContain(queryKeys.weeklyReview);
  expect(coreInvalidationPlans.briefing.keys).toContain(
    queryKeys.dashboardResearch,
  );
  expect(coreInvalidationPlans.transactions.keys).toContain(queryKeys.orders);
});
