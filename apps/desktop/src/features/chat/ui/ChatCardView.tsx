import type { ReactElement } from "react";
import { Card, Text } from "../../../shared/ds";
import type { ChatCardRef } from "../../../shared/ipc";
import { chatText } from "../messages";
import { cardLabel } from "./labels";

export const ChatCardView = (props: {
  readonly card: ChatCardRef;
}): ReactElement => (
  <Card title={cardLabel(props.card.kind)}>
    <Text variant="body-sm">{chatText("chat.cardBody", "ko")}</Text>
  </Card>
);
