import type { ReactElement } from "react";
import { TimestampText } from "../../../shared/ds";
import type { PortfolioView, ScreenSources } from "../../../shared/ipc";
import { useAllocation, useHoldingStops } from "../model/portfolio";
import { HoldingsStamp } from "./HoldingsCard";

export const PositionsStamp = (props: {
  readonly view: PortfolioView;
  readonly load: ScreenSources["holdingStops"];
}): ReactElement => (
  <HoldingsStamp
    holdings={props.view.holdings}
    stops={useHoldingStops(props.load)}
    recordedAt={props.view.recordedAt}
  />
);

export const AllocationStamp = (props: {
  readonly load: ScreenSources["allocation"];
}): ReactElement | null => {
  const view = useAllocation(props.load);
  return view.status === "ready" && view.data.recordedAt !== undefined ? (
    <TimestampText value={view.data.recordedAt} />
  ) : null;
};

export const EmptyStamp = (): null => null;
