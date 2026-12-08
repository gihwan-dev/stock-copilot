import type { ReactElement } from "react";
import { Inline, SegmentedControl, Stack, Text } from "../../../shared/ds";
import type {
  CandidateMarketView,
  QuantComparisonRowView,
} from "../../../shared/ipc";
import {
  emptyInputValue,
  parseInputValue,
  type EntityId,
  type InputValue,
} from "../../../shared/lib";
import { researchText } from "../messages";
import { ComparisonTable } from "./DeterministicPanels";

export type MarketFilter = "all" | CandidateMarketView;

const filterValue = (market: MarketFilter): InputValue => {
  const parsed = parseInputValue(market);
  return parsed.kind === "ok" ? parsed.value : emptyInputValue;
};

const parseMarketFilter = (value: InputValue): MarketFilter => {
  if (value === filterValue("kr")) return "kr";
  if (value === filterValue("us")) return "us";
  return "all";
};

const marketOptions = [
  { value: filterValue("all"), label: researchText.marketAll },
  { value: filterValue("kr"), label: researchText.marketKr },
  { value: filterValue("us"), label: researchText.marketUs },
] as const;

const marketFilterBar = (
  selectedMarket: MarketFilter,
  onSelectMarket: (market: MarketFilter) => void,
): ReactElement => (
  <Inline gap="space-2" align="center" justify="between" wrap="wrap">
    <Text variant="label" tone="ink-muted">
      {researchText.marketFilterLabel}
    </Text>
    <SegmentedControl
      label={researchText.marketFilterLabel}
      options={marketOptions}
      value={filterValue(selectedMarket)}
      onChange={(value): void => {
        onSelectMarket(parseMarketFilter(value));
      }}
    />
  </Inline>
);

export const ComparisonPanel = (props: {
  readonly rows: readonly QuantComparisonRowView[];
  readonly selectedMarket: MarketFilter;
  readonly onSelectMarket: (market: MarketFilter) => void;
  readonly open: (symbol: EntityId) => void;
}): ReactElement => {
  const visibleRows =
    props.selectedMarket === "all"
      ? props.rows
      : props.rows.filter((row) => row.market === props.selectedMarket);
  return (
    <Stack gap="space-2">
      {marketFilterBar(props.selectedMarket, props.onSelectMarket)}
      {visibleRows.length === 0 ? (
        <Text variant="body-sm" tone="ink-muted">
          {researchText.filteredMarketEmpty}
        </Text>
      ) : (
        <ComparisonTable rows={visibleRows} open={props.open} />
      )}
    </Stack>
  );
};
