import { expect, test } from "vitest";
import type { KeyCheck } from "../../../shared/ipc";
import { parseTimestamp, type Timestamp } from "../../../shared/lib";
import { connectionLine, requestNotice } from "./key-status";

const stamp = (): Timestamp => {
  const parsed = parseTimestamp("2026-12-06T15:10:00+09:00");
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

const confirmed = (): KeyCheck => ({
  result: "confirmed",
  checked_at: stamp(),
});

test("a request in flight always reads as checking, even before the key is saved", () => {
  expect(connectionLine("unset", undefined, "pending")).toStrictEqual({
    kind: "checking",
  });
  expect(connectionLine("set", confirmed(), "pending")).toStrictEqual({
    kind: "checking",
  });
});

test("an unsaved key shows no connection line", () => {
  expect(connectionLine("unset", null, "idle")).toStrictEqual({
    kind: "hidden",
  });
  expect(connectionLine("unset", confirmed(), "saved")).toStrictEqual({
    kind: "hidden",
  });
});

test("a saved key without a check asks for one", () => {
  expect(connectionLine("set", null, "idle")).toStrictEqual({
    kind: "unchecked",
  });
  expect(connectionLine("set", undefined, "saved")).toStrictEqual({
    kind: "unchecked",
  });
});

test.each([
  "confirmed" as const,
  "key_rejected" as const,
  "quota_exceeded" as const,
  "rate_limited" as const,
  "ip_blocked" as const,
  "account_action" as const,
  "unreachable" as const,
  "service_trouble" as const,
])("a %s check shows its result and time", (result) => {
  expect(
    connectionLine("set", { result, checked_at: stamp() }, "failed"),
  ).toStrictEqual({ kind: "result", result, checkedAt: stamp() });
});

test("a failed request names whether saving or checking failed", () => {
  expect(requestNotice("failed", "save")).toBe("save-failed");
  expect(requestNotice("failed", "check")).toBe("check-failed");
  expect(requestNotice("saved", "check")).toBe("none");
  expect(requestNotice("pending", "save")).toBe("none");
  expect(requestNotice("idle", "save")).toBe("none");
});
