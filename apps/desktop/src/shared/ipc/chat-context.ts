import { z } from "zod";
import { freeTextSchema, type FreeText, type Ticker } from "../lib";
import type { ChatTurnStart } from "./chat-types";

const horizons = {
  "few-days": "FewDays",
  "weeks-to-months": "WeeksToMonths",
  "half-year": "HalfYearOrMore",
  hours: "Hours",
} as const;

const markets = { kr: "Kr", us: "Us" } as const;

export const quoteListSchema = z
  .array(z.object({ source: freeTextSchema, text: freeTextSchema }))
  .optional();

type WireQuote = { readonly source: FreeText; readonly text: FreeText };

type WireContext = {
  readonly symbol: Ticker | null;
  readonly market: "Kr" | "Us" | null;
  readonly horizon:
    "FewDays" | "WeeksToMonths" | "HalfYearOrMore" | "Hours" | null;
  readonly quotes?: WireQuote[];
};

const marketOf = (start: ChatTurnStart): WireContext["market"] =>
  start.context?.market === undefined ? null : markets[start.context.market];

const horizonOf = (start: ChatTurnStart): WireContext["horizon"] =>
  start.context?.horizon === undefined ? null : horizons[start.context.horizon];

export const chatWireContext = (start: ChatTurnStart): WireContext | null => {
  const quotes = start.quotes ?? [];
  if (start.context === undefined && quotes.length === 0) return null;
  const context = {
    symbol: start.context?.symbol ?? null,
    market: marketOf(start),
    horizon: horizonOf(start),
  };
  return quotes.length === 0
    ? context
    : {
        ...context,
        quotes: quotes.map((quote) => ({
          source: quote.source,
          text: quote.text,
        })),
      };
};
