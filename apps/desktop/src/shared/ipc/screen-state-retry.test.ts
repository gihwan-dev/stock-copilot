import { expect, test } from "vitest";
import { coreInvalidationPlans, err, ok, queryKeys, type Result } from "../lib";
import type { IpcFailure } from "./schema";
import { retryableRefetchMs } from "./screen-state";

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

test("dashboardResearch query key is invalidated alongside portfolio, jobs, and briefing events", () => {
  expect(coreInvalidationPlans.portfolio.keys).toContain(
    queryKeys.dashboardResearch,
  );
  expect(coreInvalidationPlans.jobs.keys).toContain(
    queryKeys.dashboardResearch,
  );
  expect(coreInvalidationPlans.briefing.keys).toContain(
    queryKeys.dashboardResearch,
  );
  expect(coreInvalidationPlans.transactions.keys).toContain(queryKeys.orders);
});
