import type { ReactElement } from "react";
import { Button, Inline, Text } from "../../../shared/ds";
import type { EntityId, FreeText, Quote } from "../../../shared/lib";
import { chatText } from "../messages";
import type { Transcript } from "../model/transcript";
import { resendOffer, type ResendOffer } from "../model/view";

const ChatResend = (props: {
  readonly offer: Exclude<ResendOffer, { readonly kind: "none" }>;
  readonly live: EntityId | undefined;
  readonly onResend: (message: FreeText, quotes: readonly Quote[]) => void;
}): ReactElement => {
  const offer = props.offer;
  if (offer.kind !== "offer")
    return (
      <Text variant="caption" tone="ink-muted">
        {chatText(
          offer.kind === "repeats" ? "chat.resendRepeats" : "chat.resendUnsure",
          "ko",
        )}
      </Text>
    );
  return (
    <Inline gap="space-2">
      <Button
        variant="secondary"
        size="control-height-sm"
        disabled={props.live === undefined ? "enabled" : "disabled"}
        onClick={(): void => {
          props.onResend(offer.question, offer.quotes);
        }}
      >
        {chatText("chat.resend", "ko")}
      </Button>
    </Inline>
  );
};

export const resendRow = (
  transcript: Transcript,
  live: EntityId | undefined,
  onResend: (message: FreeText, quotes: readonly Quote[]) => void,
): ReactElement | undefined => {
  const offer = resendOffer(transcript);
  return offer.kind === "none" ? undefined : (
    <ChatResend key="resend" offer={offer} live={live} onResend={onResend} />
  );
};
