import { expect, test } from "vitest";
import { text } from "../lib";
import { statusIpcText } from "./messages";
import { settleSelfCheck, settleStatus } from "./status-schema";
import { wire } from "./schema";
import { responses } from "./testing/responses";

test("settleSelfCheck shows one problem or clear", () => {
  expect(
    settleSelfCheck({ status: "ok", data: wire(responses.getSelfCheck) }),
  ).toStrictEqual({
    kind: "ok",
    value: { kind: "problem", problem: "claude-missing" },
  });
  expect(
    settleSelfCheck({ status: "ok", data: wire({ problem: "none" }) }),
  ).toStrictEqual({ kind: "ok", value: { kind: "clear" } });
  expect(
    settleSelfCheck({ status: "ok", data: wire({ problem: "mcp-broken" }) })
      .kind,
  ).toBe("err");
});

test("settleStatus names sources from messages and keeps the AI wait time", () => {
  const result = settleStatus({
    status: "ok",
    data: wire(responses.getStatus),
  });
  expect(result.kind).toBe("ok");
  if (result.kind === "ok") {
    expect(result.value.aiRuntime).toStrictEqual({ kind: "ready" });
    expect(result.value.aiLimit.kind).toBe("waiting");
    expect(result.value.sources.map((row) => row.name)).toStrictEqual([
      text("source.kind-disclosure", "ko"),
      text("source.yonhap", "ko"),
    ]);
    expect(result.value.sources[0]?.lastSuccess).toBeUndefined();
  }
  expect(
    settleStatus({
      status: "ok",
      data: wire({
        ...responses.getStatus,
        sources: [{ source: "x", last_success: null }],
      }),
    }).kind,
  ).toBe("err");
});

test("settleStatus translates check records and runtime problems", () => {
  const result = settleStatus({
    status: "ok",
    data: wire({
      ai_runtime: "missing",
      ai_runtime_problem: "ai-env-mcp-servers",
      ai_resumes_at: null,
      sources: [],
      records: [
        {
          id: "check-1",
          at: "2026-11-25T15:00:00+09:00",
          check: "ai-environment",
          detail: "ai-env-mcp-servers",
        },
        {
          id: "check-2",
          at: "2026-11-25T14:55:00+09:00",
          check: "order-prerequisite",
          detail: "order-risk-notice",
        },
      ],
    }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.aiRuntime).toStrictEqual({
    kind: "unavailable",
    reason: statusIpcText("runtime.ai-env-mcp-servers", "ko"),
  });
  expect(
    result.value.records.map((row) => [row.id, row.check, row.detail]),
  ).toStrictEqual([
    [
      "check-1",
      statusIpcText("check.ai-environment", "ko"),
      statusIpcText("detail.ai-env-mcp-servers", "ko"),
    ],
    [
      "check-2",
      statusIpcText("check.order-prerequisite", "ko"),
      statusIpcText("detail.order-risk-notice", "ko"),
    ],
  ]);
});

test("settleStatus translates ai usage rows", () => {
  const result = settleStatus({
    status: "ok",
    data: wire({
      ai_runtime: "ready",
      ai_resumes_at: null,
      sources: [],
      ai_usage: [
        { task: "morning-briefing", tokens: "615", seconds: "30" },
        { task: "chat", tokens: "415", seconds: "20" },
      ],
    }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(
    result.value.aiUsage.map((row) => [
      row.id,
      row.task,
      row.tokens,
      row.seconds,
    ]),
  ).toStrictEqual([
    [
      "morning-briefing",
      statusIpcText("task.morning-briefing", "ko"),
      "615",
      "30",
    ],
    ["chat", statusIpcText("task.chat", "ko"), "415", "20"],
  ]);
});

test("settleStatus rejects unknown runtime problems, check kinds, and malformed usage", () => {
  expect(
    settleStatus({
      status: "ok",
      data: wire({ ...responses.getStatus, ai_runtime_problem: "unknown" }),
    }).kind,
  ).toBe("err");
  expect(
    settleStatus({
      status: "ok",
      data: wire({
        ...responses.getStatus,
        records: [
          {
            id: "check-1",
            at: "2026-11-25T15:00:00+09:00",
            check: "unknown-check",
            detail: "healthy",
          },
        ],
      }),
    }).kind,
  ).toBe("err");
  expect(
    settleStatus({
      status: "ok",
      data: wire({
        ...responses.getStatus,
        ai_usage: [{ task: "chat", tokens: "bad-number", seconds: "10" }],
      }),
    }).kind,
  ).toBe("err");
});
