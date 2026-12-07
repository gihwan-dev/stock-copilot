import { expect, test } from "vitest";
import { settleChatHistory } from "./chat-schema";
import { settleChatTurn } from "./chat-turn-schema";
import { wire } from "./schema";

const turn = (
  status: "Failed" | "Completed",
  reason: "InvalidResponse" | null,
): ReturnType<typeof settleChatTurn> =>
  settleChatTurn({
    status: "ok",
    data: wire({
      session_id: "main-chat",
      turn_id: "turn-1",
      run_id: "run-1",
      status,
      mode: "FreshAnalysis",
      actual_model: null,
      first_token_latency_ms: null,
      resets_at_unix_seconds: null,
      failure_reason: reason,
    }),
  });

test("a settled failed turn keeps the reason the app sent", () => {
  expect(turn("Failed", "InvalidResponse")).toStrictEqual({
    kind: "ok",
    value: { status: "failed", failure: "invalid-response" },
  });
  expect(turn("Completed", null)).toStrictEqual({
    kind: "ok",
    value: { status: "completed" },
  });
});

test("a stored failed reply keeps its reason and other entries carry none", () => {
  const history = settleChatHistory({
    status: "ok",
    data: wire({
      session_id: "main-chat",
      entries: [
        {
          sequence: 1,
          at_unix_seconds: "1",
          turn_id: "old",
          role: "User",
          text: "question",
          status: null,
          cards: [],
          sources: [],
        },
        {
          sequence: 2,
          at_unix_seconds: "2",
          turn_id: "old",
          role: "Assistant",
          text: "",
          status: "Failed",
          cards: [],
          sources: [],
          failure_reason: "InvalidCredential",
        },
      ],
      active_turn: null,
    }),
  });
  expect(
    history.kind === "ok"
      ? history.value.entries.map((entry) => entry.failure)
      : [],
  ).toStrictEqual([undefined, "credential"]);
});
