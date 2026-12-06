import type { ReactElement } from "react";
import { Money, Percent, Stack, Text } from "../../../shared/ds";
import type { HoldingStopView } from "../../../shared/ipc";
import { instrumentsText, type InstrumentsMessageKey } from "../messages";
import { DetailLine } from "./DetailLine";

const captionOf = {
  holding: "stopNote",
  "price-below": "stopBelow",
  breached: "stopBreached",
} as const satisfies Record<HoldingStopView["standing"], InstrumentsMessageKey>;

export const HoldingStop = (props: {
  readonly stop: HoldingStopView | undefined;
}): ReactElement => {
  if (props.stop === undefined) {
    return (
      <Text variant="caption" tone="ink-muted">
        {instrumentsText("stopUnknown", "ko")}
      </Text>
    );
  }
  return (
    <Stack gap="space-1">
      <DetailLine label={instrumentsText("stopLine", "ko")}>
        <Money value={props.stop.line} />
      </DetailLine>
      <DetailLine label={instrumentsText("stopGap", "ko")}>
        <Percent value={props.stop.gapRate} />
      </DetailLine>
      <Text variant="caption" tone="ink-muted">
        {instrumentsText(captionOf[props.stop.standing], "ko")}
      </Text>
    </Stack>
  );
};
