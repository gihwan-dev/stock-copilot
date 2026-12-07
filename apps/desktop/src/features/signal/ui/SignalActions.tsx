import { useState, type ReactElement } from "react";
import { Button, Disclosure, Stack, Text, TextField } from "../../../shared/ds";
import type { OrderRequestOutcome, SignalCardView } from "../../../shared/ipc";
import {
  emptyInputValue,
  type EntityId,
  type InputValue,
} from "../../../shared/lib";
import { signalText } from "../messages";
import { cardAction } from "../model/signals";

export type SignalHandlers = {
  readonly outcomeOf: (card: EntityId) => OrderRequestOutcome | undefined;
  readonly onRequestApproval: (card: EntityId, proposal: EntityId) => void;
  readonly onSkip: (card: SignalCardView, reason: InputValue) => void;
};

export const Actions = (props: {
  readonly card: SignalCardView;
  readonly handlers: SignalHandlers;
}): ReactElement => {
  const [reason, setReason] = useState<InputValue>(emptyInputValue);
  const action = cardAction(props.card);
  const skip = (
    <Disclosure title={signalText("skip", "ko")}>
      <Stack gap="space-2">
        <TextField
          label={signalText("skipReason", "ko")}
          hint={signalText("skipReasonHint", "ko")}
          value={reason}
          onChange={setReason}
        />
        <Button
          variant="ghost"
          onClick={(): void => {
            props.handlers.onSkip(props.card, reason);
          }}
        >
          {signalText("confirmSkip", "ko")}
        </Button>
      </Stack>
    </Disclosure>
  );
  switch (action.kind) {
    case "order":
      return (
        <Stack gap="space-2">
          <Button
            variant="primary"
            onClick={(): void => {
              props.handlers.onRequestApproval(props.card.id, action.proposal);
            }}
          >
            {signalText("order", "ko")}
          </Button>
          {skip}
        </Stack>
      );
    case "market-closed":
      return <Stack gap="space-2">{[]}</Stack>;
    case "switch-off":
      return (
        <Stack gap="space-2">
          <Text variant="body-sm" tone="ink-muted">
            {signalText("switchOff", "ko")}
          </Text>
          {skip}
        </Stack>
      );
    case "no-order":
    case "zero-quantity":
      return skip;
  }
};
