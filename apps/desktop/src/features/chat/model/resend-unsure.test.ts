import { expect, test } from "vitest";
import type { ChatStreamChunk, ChatToolTopic } from "../../../shared/ipc";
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
  type Transcript,
} from "./transcript";
import { resendOffer } from "./view";

const turn = ((): EntityId => {
  const parsed = parseEntityId("turn-1");
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
})();

const question = ((): FreeText => {
  const parsed = parseFreeText("question");
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
})();

const after = (chunks: readonly ChatStreamChunk[]): Transcript =>
  chunks.reduce(
    (current, chunk, index) => {
      const sequence = parseCount(index + 1);
      return sequence.kind === "ok"
        ? applyEvent(current, { sequence: sequence.value, turn, chunk })
        : expect.unreachable();
    },
    beginExchange(emptyTranscript, turn, question),
  );

const started = (topic: ChatToolTopic): ChatStreamChunk => ({
  kind: "content",
  content: { kind: "tool-started", topic },
});

const invalidResponse: ChatStreamChunk = {
  kind: "end",
  end: { kind: "failed", reason: "invalid-response" },
};

test("a change tool that started without a finish event blocks the resend", () => {
  expect(
    resendOffer(after([started("add-watchlist"), invalidResponse])),
  ).toStrictEqual({ kind: "unsure", changes: ["add-watchlist"] });
  expect(
    resendOffer(
      after([
        started("change-schedule"),
        { kind: "end", end: { kind: "interrupted" } },
      ]),
    ).kind,
  ).toBe("unsure");
});

test("a change tool that started and then failed still blocks the resend", () => {
  expect(
    resendOffer(
      after([
        started("approval-request"),
        {
          kind: "content",
          content: {
            kind: "tool-finished",
            topic: "approval-request",
            status: "failed",
          },
        },
        invalidResponse,
      ]),
    ).kind,
  ).toBe("unsure");
});

test("a finished change keeps the stronger already-changed notice", () => {
  expect(
    resendOffer(
      after([
        started("add-watchlist"),
        {
          kind: "content",
          content: {
            kind: "tool-finished",
            topic: "add-watchlist",
            status: "succeeded",
          },
        },
        invalidResponse,
      ]),
    ),
  ).toStrictEqual({ kind: "repeats", changes: ["add-watchlist"] });
});

test("read-only tools that started still allow the resend", () => {
  expect(
    resendOffer(after([started("candles"), started("news"), invalidResponse]))
      .kind,
  ).toBe("offer");
});

test("update-thesis without completion blocks the resend with an unsure notice", () => {
  expect(
    resendOffer(after([started("update-thesis"), invalidResponse])),
  ).toStrictEqual({ kind: "unsure", changes: ["update-thesis"] });
  expect(
    resendOffer(
      after([
        started("update-thesis"),
        {
          kind: "content",
          content: {
            kind: "tool-finished",
            topic: "update-thesis",
            status: "failed",
          },
        },
        invalidResponse,
      ]),
    ),
  ).toStrictEqual({ kind: "unsure", changes: ["update-thesis"] });
});

test("completed update-thesis on a failed turn shows the repeats notice", () => {
  expect(
    resendOffer(
      after([
        started("update-thesis"),
        {
          kind: "content",
          content: {
            kind: "tool-finished",
            topic: "update-thesis",
            status: "succeeded",
          },
        },
        invalidResponse,
      ]),
    ),
  ).toStrictEqual({ kind: "repeats", changes: ["update-thesis"] });
});

test("read-only thesis and estimate tools still allow resending a failed turn", () => {
  expect(
    resendOffer(
      after([
        started("thesis"),
        {
          kind: "content",
          content: {
            kind: "tool-finished",
            topic: "thesis",
            status: "succeeded",
          },
        },
        started("estimate"),
        {
          kind: "content",
          content: {
            kind: "tool-finished",
            topic: "estimate",
            status: "succeeded",
          },
        },
        invalidResponse,
      ]),
    ),
  ).toStrictEqual({ kind: "offer", question, quotes: [] });
});

test("submit-estimate is classified as a state-changing topic on failed turns", () => {
  expect(
    resendOffer(after([started("submit-estimate"), invalidResponse])),
  ).toStrictEqual({ kind: "unsure", changes: ["submit-estimate"] });
  expect(
    resendOffer(
      after([
        started("submit-estimate"),
        {
          kind: "content",
          content: {
            kind: "tool-finished",
            topic: "submit-estimate",
            status: "succeeded",
          },
        },
        invalidResponse,
      ]),
    ),
  ).toStrictEqual({ kind: "repeats", changes: ["submit-estimate"] });
});
