import { expect, test } from "vitest";
import type { HoldingStopsView, IpcFailure } from "../../../shared/ipc";
import {
  err,
  ok,
  parseEntityId,
  parseMoney,
  parsePercentDisplay,
} from "../../../shared/lib";
import { holdingStopsPolling } from "./portfolio";

const readyView = (): HoldingStopsView | undefined => {
  const first = parseEntityId("005930");
  const second = parseEntityId("000660");
  const line = parseMoney("64000", "KRW");
  const gapRate = parsePercentDisplay("10.36");
  if (first.kind !== "ok" || second.kind !== "ok") return undefined;
  if (line.kind !== "ok" || gapRate.kind !== "ok") return undefined;
  const stop = {
    line: line.value,
    gapRate: gapRate.value,
    standing: "holding" as const,
  };
  return {
    rows: [
      {
        id: first.value,
        reading: { kind: "ready", stop, storedAt: undefined },
      },
      { id: second.value, reading: { kind: "no-entry" } },
    ],
  };
};

test("holdingStopsPolling retries on failure or unavailable rows and stops when settled", () => {
  const settled = readyView();
  const missing = parseEntityId("ANT");
  expect(settled).toBeDefined();
  expect(missing.kind).toBe("ok");
  if (settled === undefined || missing.kind !== "ok") return;
  const timeout: IpcFailure = { kind: "timeout" };
  const retryable: IpcFailure = {
    kind: "command",
    error: { kind: "retryable" },
  };
  const partial: HoldingStopsView = {
    rows: [
      ...settled.rows,
      { id: missing.value, reading: { kind: "unavailable" } },
    ],
  };
  expect(holdingStopsPolling(undefined)).toBe("settled");
  expect(holdingStopsPolling(err(timeout))).toBe("retry");
  expect(holdingStopsPolling(err(retryable))).toBe("retry");
  expect(holdingStopsPolling(ok(partial))).toBe("retry");
  expect(holdingStopsPolling(ok(settled))).toBe("settled");
  expect(holdingStopsPolling(ok({ rows: [] }))).toBe("settled");
});
