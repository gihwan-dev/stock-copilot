import type { ReactElement } from "react";
import { Badge, Inline, Text, TimestampText } from "../../../shared/ds";
import type { Timestamp } from "../../../shared/lib";
import { instrumentsText } from "../messages";
import type { InstrumentsRefetchPhase } from "../model/instruments";

export const InstrumentListMeta = (props: {
  readonly asOf: Timestamp | undefined;
  readonly phase: InstrumentsRefetchPhase;
}): ReactElement | null =>
  props.asOf === undefined && props.phase === "idle" ? null : (
    <Inline gap="space-2" align="center" justify="between" wrap="wrap">
      {props.asOf === undefined ? (
        []
      ) : (
        <Inline gap="space-1" align="center">
          <Text variant="caption" tone="ink-muted">
            {instrumentsText("asOf", "ko")}
          </Text>
          <TimestampText value={props.asOf} variant="caption" />
        </Inline>
      )}
      {props.phase === "fetching" ? (
        <Badge tone="primary">{instrumentsText("refreshing", "ko")}</Badge>
      ) : (
        []
      )}
    </Inline>
  );
