import { expect, test } from "vitest";
import type {
  ChatFailureReason,
  ChatHistory,
  ChatStreamChunk,
} from "../../../shared/ipc";
import {
  parseCount,
  parseEntityId,
  parseFreeText,
  type EntityId,
  type FreeText,
} from "../../../shared/lib";
import {
  applyEvent,
  beginExchange,
  emptyTranscript,
  fromHistory,
  settleExchange,
  type Transcript,
} from "./transcript";
import { resendOffer } from "./view";

const id = (raw: "turn-1" | "turn-2"): EntityId => {
  const parsed = parseEntityId(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};
const words = (raw: "question" | "answer"): FreeText => {
  const parsed = parseFreeText(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

const turn = id("turn-1");
const started = beginExchange(emptyTranscript, turn, words("question"));

const after = (
  start: Transcript,
  chunks: readonly ChatStreamChunk[],
): Transcript =>
  chunks.reduce((current, chunk, index) => {
    const sequence = parseCount(index + 1);
    return sequence.kind === "ok"
      ? applyEvent(current, { sequence: sequence.value, turn, chunk })
      : expect.unreachable();
  }, start);

const failedWith = (reason: ChatFailureReason): ChatStreamChunk => ({
  kind: "end",
  end: { kind: "failed", reason },
});

test("a reply that failed without changing anything offers the same question again", () => {
  expect(
    resendOffer(after(started, [failedWith("invalid-response")])),
  ).toStrictEqual({
    kind: "offer",
    question: words("question"),
    quotes: [],
  });
  expect(
    resendOffer(after(started, [{ kind: "end", end: { kind: "interrupted" } }]))
      .kind,
  ).toBe("offer");
  expect(resendOffer(started).kind).toBe("none");
  expect(
    resendOffer(after(started, [{ kind: "end", end: { kind: "done" } }])).kind,
  ).toBe("none");
});

test("reasons that a resend cannot fix keep their own guidance", () => {
  const reasons = [
    "credential",
    "connection",
    "isolation",
    "forbidden-tool",
    "empty-message",
    "too-long",
  ] as const;
  expect(
    reasons.map(
      (reason) => resendOffer(after(started, [failedWith(reason)])).kind,
    ),
  ).toStrictEqual(reasons.map(() => "none"));
});

test("a failed reply that already changed something warns instead of offering a resend", () => {
  const changed = after(started, [
    {
      kind: "content",
      content: {
        kind: "tool-finished",
        topic: "add-watchlist",
        status: "succeeded",
      },
    },
    failedWith("invalid-response"),
  ]);
  expect(resendOffer(changed)).toStrictEqual({
    kind: "repeats",
    changes: ["add-watchlist"],
  });
});

test("only the latest exchange can be resent", () => {
  const failed = after(started, [failedWith("invalid-response")]);
  const next = beginExchange(failed, id("turn-2"), words("answer"));
  expect(resendOffer(next).kind).toBe("none");
});

test("the settled response reason replaces the generic failure", () => {
  const settled = settleExchange(started, turn, {
    status: "failed",
    failure: "credential",
  });
  expect(settled.exchanges[0]?.reply.failure).toBe("credential");
  expect(resendOffer(settled).kind).toBe("none");
  const unknown = settleExchange(started, turn, "failed");
  expect(unknown.exchanges[0]?.reply.failure).toBeUndefined();
  expect(resendOffer(unknown).kind).toBe("offer");
});

test("a failed reply restored from history keeps its reason and offers no resend", () => {
  const history: ChatHistory = {
    entries: [
      {
        turn,
        role: "user",
        text: words("question"),
        status: undefined,
        cards: [],
        sources: [],
      },
      {
        turn,
        role: "assistant",
        text: words("answer"),
        status: "failed",
        cards: [],
        sources: [],
        failure: "credential",
      },
    ],
    active: undefined,
  };
  const restored = fromHistory(history);
  expect(restored.exchanges[0]?.reply.failure).toBe("credential");
  expect(resendOffer(restored).kind).toBe("none");
});
