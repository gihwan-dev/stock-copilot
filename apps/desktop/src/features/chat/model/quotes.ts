import type { ChatHistory } from "../../../shared/ipc";
import type { EntityId, Quote } from "../../../shared/lib";
import type { Transcript } from "./transcript";

export type QuoteDraft = {
  readonly items: readonly Quote[];
  readonly change: (next: readonly Quote[]) => void;
  readonly accept: (sent: readonly Quote[]) => void;
};

export const withoutSent = (
  quotes: readonly Quote[],
  sent: readonly Quote[],
): readonly Quote[] =>
  quotes.some((quote) => sent.includes(quote))
    ? quotes.filter((quote) => !sent.includes(quote))
    : quotes;

export const withoutQuote = (
  quotes: readonly Quote[],
  removed: Quote,
): readonly Quote[] => quotes.filter((quote) => quote !== removed);

export const withQuotes = (
  transcript: Transcript,
  turn: EntityId,
  quotes: readonly Quote[],
): Transcript =>
  quotes.length === 0
    ? transcript
    : {
        exchanges: transcript.exchanges.map((exchange) =>
          exchange.turn === turn ? { ...exchange, quotes } : exchange,
        ),
      };

export const withHistoryQuotes = (
  transcript: Transcript,
  history: ChatHistory,
): Transcript =>
  history.entries
    .filter((entry) => entry.role === "user")
    .reduce(
      (current, entry) => withQuotes(current, entry.turn, entry.quotes ?? []),
      transcript,
    );
