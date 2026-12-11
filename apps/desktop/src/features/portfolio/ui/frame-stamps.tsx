import type { ReactElement } from "react";
import { Inline, Text, TimestampText } from "../../../shared/ds";
import type { PortfolioView, ScreenSources } from "../../../shared/ipc";
import type { Timestamp, UiText } from "../../../shared/lib";
import { portfolioText } from "../messages";
import { useAllocation, useHoldingStops } from "../model/portfolio";
import { cardTimestamp } from "./HoldingsCard";

const Tagged = (props: {
  readonly tag: UiText;
  readonly stamp: ReactElement | undefined;
}): ReactElement | null =>
  props.stamp === undefined ? null : (
    <Inline gap="space-1" align="center">
      <Text variant="caption">{props.tag}</Text>
      {props.stamp}
    </Inline>
  );

const valued = (at: Timestamp | undefined): ReactElement | null => (
  <Tagged
    tag={portfolioText("valuedAtTag", "ko")}
    stamp={at === undefined ? undefined : <TimestampText value={at} />}
  />
);

export const OverviewStamp = (props: {
  readonly view: PortfolioView;
}): ReactElement | null => valued(props.view.recordedAt);

export const PositionsStamp = (props: {
  readonly view: PortfolioView;
  readonly load: ScreenSources["holdingStops"];
}): ReactElement | null => (
  <Tagged
    tag={portfolioText("quotedAtTag", "ko")}
    stamp={cardTimestamp(
      props.view.holdings,
      useHoldingStops(props.load),
      props.view.recordedAt,
    )}
  />
);

export const AllocationStamp = (props: {
  readonly load: ScreenSources["allocation"];
}): ReactElement | null => {
  const view = useAllocation(props.load);
  return valued(view.status === "ready" ? view.data.recordedAt : undefined);
};
