import type { ReactElement } from "react";
import { Button, ChatInput, Stack } from "../../../shared/ds";
import type { EntityId, FreeText, Quote } from "../../../shared/lib";
import { chatText } from "../messages";
import { useCancelChat } from "../model/queries";
import { withoutQuote } from "../model/quotes";
import { QuoteChips, useQuoteDraft } from "./QuoteChips";

const StopButton = (props: { readonly live: EntityId }): ReactElement => {
  const stopTurn = useCancelChat();
  return (
    <Button
      variant="secondary"
      size="control-height-sm"
      onClick={(): void => {
        stopTurn(props.live);
      }}
    >
      {chatText("chat.stop", "ko")}
    </Button>
  );
};

export const ChatComposer = (props: {
  readonly live: EntityId | undefined;
  readonly draft: FreeText;
  readonly onDraftChange: (draft: FreeText) => void;
  readonly onSend: (message: FreeText, quotes: readonly Quote[]) => void;
}): ReactElement => {
  const quotes = useQuoteDraft();
  const input = (
    <ChatInput
      secondaryAction={
        props.live === undefined ? undefined : <StopButton live={props.live} />
      }
      layout="compact"
      draft={props.draft}
      onDraftChange={props.onDraftChange}
      status={props.live === undefined ? "ready" : "sending"}
      onSend={(message): void => {
        props.onSend(message, quotes.items);
        quotes.change([]);
      }}
    />
  );
  return quotes.items.length === 0 ? (
    input
  ) : (
    <Stack gap="space-2">
      <QuoteChips
        quotes={quotes.items}
        onRemove={(quote): void => {
          quotes.change(withoutQuote(quotes.items, quote));
        }}
      />
      {input}
    </Stack>
  );
};
