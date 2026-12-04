import { parseFreeText, type FreeText, type UiText } from "./brand";

export type Quote = {
  readonly source: FreeText;
  readonly text: FreeText;
};

const quoteLimits = { count: 5, text: 2000, source: 80 } as const;

const clip = (
  value: FreeText | UiText,
  limit: 2000 | 80,
): FreeText | undefined => {
  const points = Array.from(value);
  const clipped =
    points.length > limit
      ? `${points
          .slice(0, limit - 1)
          .join("")
          .trimEnd()}…`
      : value;
  const parsed = parseFreeText(clipped);
  return parsed.kind === "ok" && parsed.value !== "" ? parsed.value : undefined;
};

const flatten = (value: FreeText | UiText): FreeText | undefined => {
  const parsed = parseFreeText(
    value.replaceAll(/[\p{Cc}\p{Zl}\p{Zp}\s]+/gu, " ").trim(),
  );
  return parsed.kind === "ok" ? parsed.value : undefined;
};

const trimmed = (value: FreeText): FreeText | undefined => {
  const parsed = parseFreeText(value.trim());
  return parsed.kind === "ok" ? parsed.value : undefined;
};

export const makeQuote = (
  source: FreeText | UiText,
  text: FreeText,
): Quote | undefined => {
  const label = flatten(source);
  const body = trimmed(text);
  if (label === undefined || body === undefined) return undefined;
  const clippedLabel = clip(label, quoteLimits.source);
  const clippedBody = clip(body, quoteLimits.text);
  return clippedLabel === undefined || clippedBody === undefined
    ? undefined
    : { source: clippedLabel, text: clippedBody };
};

export const quotePreview = (quote: Quote): FreeText =>
  clip(flatten(quote.text) ?? quote.text, quoteLimits.source) ?? quote.text;

export const addQuote = (
  quotes: readonly Quote[],
  quote: Quote,
): readonly Quote[] =>
  quotes.length >= quoteLimits.count ||
  quotes.some(
    (known) => known.source === quote.source && known.text === quote.text,
  )
    ? quotes
    : [...quotes, quote];
