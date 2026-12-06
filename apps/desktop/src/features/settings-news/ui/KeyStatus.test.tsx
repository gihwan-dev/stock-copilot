import { expect, test } from "vitest";
import { Stack, Text } from "../../../shared/ds";
import { parseTimestamp, type Timestamp } from "../../../shared/lib";
import { newsText } from "../messages";
import { ConnectionStatus, RequestFailure } from "./KeyStatus";

const stamp = (): Timestamp => {
  const parsed = parseTimestamp("2026-12-06T15:10:00+09:00");
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

test("a hidden line renders nothing and checking says so quietly", () => {
  expect(ConnectionStatus({ line: { kind: "hidden" } })).toBeNull();
  expect(ConnectionStatus({ line: { kind: "checking" } })).toMatchObject({
    type: Text,
    props: {
      tone: "ink-muted",
      children: newsText("news.check.checking", "ko"),
    },
  });
  expect(ConnectionStatus({ line: { kind: "unchecked" } })).toMatchObject({
    type: Text,
    props: { children: newsText("news.check.unchecked", "ko") },
  });
});

test("a confirmed key reads as connected, every failure reads as an alert with its reason", () => {
  expect(
    ConnectionStatus({
      line: { kind: "result", result: "confirmed", checkedAt: stamp() },
    }),
  ).toMatchObject({ type: Stack });
  const confirmed = ConnectionStatus({
    line: { kind: "result", result: "confirmed", checkedAt: stamp() },
  });
  expect(JSON.stringify(confirmed)).toContain(
    newsText("news.check.confirmed", "ko"),
  );
  expect(JSON.stringify(confirmed)).toContain('"tone":"primary"');
});

test.each([
  "key_rejected" as const,
  "quota_exceeded" as const,
  "rate_limited" as const,
  "ip_blocked" as const,
  "account_action" as const,
  "unreachable" as const,
  "service_trouble" as const,
])("a %s check reads as an alert with its reason and time", (result) => {
  const shown = JSON.stringify(
    ConnectionStatus({
      line: { kind: "result", result, checkedAt: stamp() },
    }),
  );
  expect(shown).toContain(newsText(`news.check.${result}`, "ko"));
  expect(shown).toContain('"tone":"alert"');
  expect(shown).toContain(newsText("news.check.lastChecked", "ko"));
  expect(shown).toContain("2026-12-06T15:10:00+09:00");
});

test("a failed request says which request failed", () => {
  expect(RequestFailure({ notice: "none" })).toBeNull();
  expect(RequestFailure({ notice: "save-failed" })).toMatchObject({
    type: Text,
    props: { tone: "alert", children: newsText("news.saveFailed", "ko") },
  });
  expect(RequestFailure({ notice: "check-failed" })).toMatchObject({
    type: Text,
    props: { tone: "alert", children: newsText("news.checkFailed", "ko") },
  });
});
