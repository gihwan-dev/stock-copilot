import type {
  ChatChangeTopic,
  ChatCardRef,
  ChatContentChunk,
  ChatEndChunk,
  ChatFailureReason,
  ChatHistory,
  ChatHistoryEntry,
  ChatNumberCheck,
  ChatSource,
  ChatStreamChunk,
  ChatStreamEvent,
  ChatToolStatus,
  ChatToolTopic,
  ChatTurnSettled,
  ChatTurnStatus,
} from "../../../shared/ipc";
import {
  appendFreeText,
  emptyFreeText,
  type Count,
  type EntityId,
  type FreeText,
  type Quote,
} from "../../../shared/lib";
import { withAttempt, withChange } from "./changes";
import { phaseOf, type ReplyPhase } from "./phase";

export type AssistantReply = {
  readonly text: FreeText;
  readonly phase: ReplyPhase;
  readonly failure: ChatFailureReason | undefined;
  readonly tool: ChatToolTopic | undefined;
  readonly cards: readonly ChatCardRef[];
  readonly sources: readonly ChatSource[];
  readonly seen: Count | undefined;
  readonly researched: "researched" | "none";
  readonly changes: readonly ChatChangeTopic[];
  readonly attempted: readonly ChatChangeTopic[];
  readonly numbers: ChatNumberCheck | "unchecked";
  readonly origin: "live" | "history";
};

export type ChatExchange = {
  readonly turn: EntityId;
  readonly question: FreeText;
  readonly reply: AssistantReply;
  readonly quotes?: readonly Quote[] | undefined;
};

export type Transcript = { readonly exchanges: readonly ChatExchange[] };

export const emptyTranscript: Transcript = { exchanges: [] };

const freshReply: AssistantReply = {
  text: emptyFreeText,
  phase: "streaming",
  failure: undefined,
  tool: undefined,
  cards: [],
  sources: [],
  seen: undefined,
  researched: "none",
  changes: [],
  attempted: [],
  numbers: "unchecked",
  origin: "live",
};

const restoredReply: AssistantReply = { ...freshReply, origin: "history" };

const stopped = (reply: AssistantReply, phase: ReplyPhase): AssistantReply => ({
  ...reply,
  tool: undefined,
  phase,
});

const withEntry = (
  exchanges: readonly ChatExchange[],
  entry: ChatHistoryEntry,
): readonly ChatExchange[] => {
  const known = exchanges.some((exchange) => exchange.turn === entry.turn);
  if (entry.role === "user")
    return known
      ? exchanges
      : [
          ...exchanges,
          { turn: entry.turn, question: entry.text, reply: restoredReply },
        ];
  if (entry.status === "in-progress") return exchanges;
  const reply: AssistantReply = {
    ...restoredReply,
    text: entry.text,
    phase: phaseOf(entry.status),
    failure: entry.failure,
    cards: entry.cards,
    sources: entry.sources,
  };
  return known
    ? exchanges.map((exchange) =>
        exchange.turn === entry.turn ? { ...exchange, reply } : exchange,
      )
    : [...exchanges, { turn: entry.turn, question: emptyFreeText, reply }];
};

export const resumableTurn = (history: ChatHistory): EntityId | undefined =>
  history.active?.state === "running" ? history.active.turn : undefined;

export const fromHistory = (history: ChatHistory): Transcript => ({
  exchanges: history.entries
    .reduce<readonly ChatExchange[]>(withEntry, [])
    .map((exchange) =>
      exchange.reply.phase !== "streaming" ||
      exchange.turn === resumableTurn(history)
        ? exchange
        : { ...exchange, reply: stopped(exchange.reply, "interrupted") },
    ),
});

export const beginExchange = (
  transcript: Transcript,
  turn: EntityId,
  question: FreeText,
): Transcript => ({
  exchanges: [...transcript.exchanges, { turn, question, reply: freshReply }],
});

const finishTool = (
  reply: AssistantReply,
  topic: ChatToolTopic,
  status: ChatToolStatus,
): AssistantReply => ({
  ...reply,
  tool: undefined,
  researched:
    topic === "web-research" && status === "succeeded"
      ? "researched"
      : reply.researched,
  changes: withChange(reply.changes, topic, status),
});

const applyContent = (
  reply: AssistantReply,
  chunk: ChatContentChunk,
): AssistantReply => {
  switch (chunk.kind) {
    case "text":
      return { ...reply, text: appendFreeText(reply.text, chunk.text) };
    case "tool-started":
      return {
        ...reply,
        tool: chunk.topic,
        attempted: withAttempt(reply.attempted, chunk.topic),
      };
    case "tool-finished":
      return finishTool(reply, chunk.topic, chunk.status);
    case "card":
      return { ...reply, cards: [...reply.cards, chunk.card] };
    case "sources":
      return { ...reply, sources: [...reply.sources, ...chunk.items] };
    case "number-check":
      return { ...reply, numbers: chunk.check };
  }
};

const applyEnd = (
  reply: AssistantReply,
  chunk: ChatEndChunk,
): AssistantReply =>
  chunk.kind === "failed"
    ? { ...stopped(reply, "failed"), failure: chunk.reason }
    : stopped(reply, chunk.kind);

const applyChunk = (
  reply: AssistantReply,
  chunk: ChatStreamChunk,
): AssistantReply =>
  chunk.kind === "content"
    ? applyContent(reply, chunk.content)
    : applyEnd(reply, chunk.end);

const freshness = (reply: AssistantReply, sequence: Count): "fresh" | "seen" =>
  reply.seen !== undefined && sequence <= reply.seen ? "seen" : "fresh";

const accepts = (
  exchange: ChatExchange,
  event: ChatStreamEvent,
): "accept" | "skip" =>
  exchange.turn === event.turn &&
  exchange.reply.phase === "streaming" &&
  freshness(exchange.reply, event.sequence) === "fresh"
    ? "accept"
    : "skip";

export const applyEvent = (
  transcript: Transcript,
  event: ChatStreamEvent,
): Transcript => ({
  exchanges: transcript.exchanges.map((exchange) =>
    accepts(exchange, event) === "skip"
      ? exchange
      : {
          ...exchange,
          reply: {
            ...applyChunk(exchange.reply, event.chunk),
            seen: event.sequence,
          },
        },
  ),
});

type Settlement = ChatTurnStatus | ChatTurnSettled | "unreachable";

const settledReply = (
  reply: AssistantReply,
  settlement: Settlement,
): AssistantReply => {
  if (settlement === "unreachable")
    return { ...stopped(reply, "failed"), failure: "connection" };
  const settled =
    typeof settlement === "object" ? settlement : { status: settlement };
  const phase = phaseOf(settled.status);
  if (phase !== "failed")
    return stopped(reply, phase === "streaming" ? "interrupted" : phase);
  return {
    ...stopped(reply, phase),
    failure: settled.failure ?? reply.failure,
  };
};

export const settleExchange = (
  transcript: Transcript,
  turn: EntityId,
  settlement: Settlement,
): Transcript => ({
  exchanges: transcript.exchanges.map((exchange) =>
    exchange.turn !== turn || exchange.reply.phase !== "streaming"
      ? exchange
      : { ...exchange, reply: settledReply(exchange.reply, settlement) },
  ),
});
