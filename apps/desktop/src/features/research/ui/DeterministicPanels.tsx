import { useState, type ReactElement } from "react";
import type { QuantComparisonRowView } from "../../../shared/ipc";
import type { EntityId } from "../../../shared/lib";
import {
  ComparisonPanel,
  ResearchInstrumentAction,
  type MarketFilter,
} from "./ComparisonGridPanel";

export { ResearchInstrumentAction };

export const ComparisonTable = (props: {
  readonly rows: readonly QuantComparisonRowView[];
  readonly open: (symbol: EntityId) => void;
}): ReactElement => {
  const [selectedMarket, setSelectedMarket] = useState<MarketFilter>("all");
  return (
    <ComparisonPanel
      rows={props.rows}
      selectedMarket={selectedMarket}
      onSelectMarket={setSelectedMarket}
      open={props.open}
    />
  );
};
