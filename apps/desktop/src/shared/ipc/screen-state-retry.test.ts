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

test("retryRefetchPhase stays idle for ready or no-data background reads and shows fetching only while retrying real failures", () => {
  const failure: Result<SamplePayload, IpcFailure> = err({ kind: "timeout" });
  const commandFailure: Result<SamplePayload, IpcFailure> = err({
    kind: "command",
    error: { kind: "retryable" },
  });
  const noData: Result<SamplePayload, IpcFailure> = err({
    kind: "command",
    error: { kind: "no-data" },
  });
  expect(retryRefetchPhase("fetching", undefined)).toBe("idle");
  expect(retryRefetchPhase("fetching", ok("ready"))).toBe("idle");
  expect(retryRefetchPhase("idle", ok("ready"))).toBe("idle");
  expect(retryRefetchPhase("fetching", noData)).toBe("idle");
  expect(retryRefetchPhase("idle", noData)).toBe("idle");
  expect(retryRefetchPhase("idle", failure)).toBe("idle");
  expect(retryRefetchPhase("paused", failure)).toBe("idle");
  expect(retryRefetchPhase("fetching", failure)).toBe("fetching");
  expect(retryRefetchPhase("fetching", commandFailure)).toBe("fetching");
});

test("dashboardResearch query key is invalidated alongside portfolio, jobs, and briefing events", () => {
  expect(coreInvalidationPlans.portfolio.keys).toContain(
    queryKeys.dashboardResearch,
  );
  expect(coreInvalidationPlans.jobs.keys).toContain(queryKeys.status);
  expect(coreInvalidationPlans.jobs.keys).toContain(queryKeys.weeklyReview);
  expect(coreInvalidationPlans.jobs.keys).toContain(queryKeys.briefings);
  expect(coreInvalidationPlans.jobs.keys).toContain(
    queryKeys.dashboardResearch,
  );
  expect(coreInvalidationPlans.jobs.keys).toContain(queryKeys.liveTelemetry);
  expect(coreInvalidationPlans.briefing.keys).toContain(queryKeys.briefings);
  expect(coreInvalidationPlans.briefing.keys).toContain(
    queryKeys.dashboardResearch,
  );
  expect(coreInvalidationPlans.briefing.keys).toContain(
    queryKeys.liveTelemetry,
  );
  expect(coreInvalidationPlans.transactions.keys).toContain(queryKeys.orders);
});
