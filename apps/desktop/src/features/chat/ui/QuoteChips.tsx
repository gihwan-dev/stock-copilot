import { createContext, use, type ReactElement } from "react";
import { Badge, DataText, IconButton, Inline, Stack } from "../../../shared/ds";
import { quotePreview, type Quote } from "../../../shared/lib";
import { chatText } from "../messages";
import type { QuoteDraft } from "../model/quotes";

const noDraft: QuoteDraft = {
  items: [],
  change: (): void => undefined,
  accept: (): void => undefined,
};

const QuoteDraftContext = createContext<QuoteDraft>(noDraft);

export const useQuoteDraft = (): QuoteDraft => use(QuoteDraftContext);

export const QuoteDraftProvider = (props: {
  readonly value: QuoteDraft | undefined;
  readonly children: ReactElement;
}): ReactElement => (
  <QuoteDraftContext value={props.value ?? noDraft}>
    {props.children}
  </QuoteDraftContext>
);

export const QuoteChips = (props: {
  readonly quotes: readonly Quote[];
  readonly onRemove?: ((quote: Quote) => void) | undefined;
}): ReactElement => (
  <Stack gap="space-1">
    {props.quotes.map((quote) => (
      <Inline
        key={`${quote.source}\n${quote.text}`}
        gap="space-2"
        align="center"
        wrap="wrap"
      >
        <Badge tone="neutral">{chatText("chat.quote", "ko")}</Badge>
        <DataText value={quote.source} variant="caption" />
        <DataText value={quotePreview(quote)} variant="caption" />
        {props.onRemove === undefined ? (
          <Stack gap="space-1">{[]}</Stack>
        ) : (
          <IconButton
            icon="x"
            label={chatText("chat.removeQuote", "ko")}
            size="control-height-sm"
            onClick={(): void => {
              if (props.onRemove !== undefined) props.onRemove(quote);
            }}
          />
        )}
      </Inline>
    ))}
  </Stack>
);
