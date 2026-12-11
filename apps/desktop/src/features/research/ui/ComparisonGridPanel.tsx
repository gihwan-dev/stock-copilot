import type { ReactElement } from "react";
import {
  Disclosure,
  Divider,
  Inline,
  SegmentedControl,
  Stack,
  Text,
} from "../../../shared/ds";
import type {
  CandidateMarketView,
  QuantComparisonRowView,
  ResearchEntryView,
  ResearchSource,
} from "../../../shared/ipc";
import {
  emptyInputValue,
  parseFreeText,
  parseInputValue,
  type EntityId,
  type ExternalUrl,
  type FreeText,
  type InputValue,
} from "../../../shared/lib";
import { researchText } from "../messages";
import {
  filterEntriesByMarket,
  filterUnmatchedEntries,
  partitionComparisonRows,
  selectFocusCandidates,
} from "../model/candidate-view";
import { CandidateExtraEntries } from "./CandidateExtraEntries";
import { CandidateFocusPanel } from "./CandidateFocusPanel";
import { ComparisonTable, FiscalFootnote } from "./DeterministicPanels";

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
  <Inline gap="space-3" align="center" wrap="wrap">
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

const formatStockCount = (
  rows: readonly QuantComparisonRowView[],
): FreeText | undefined => {
  const parsed = parseFreeText(
    `${rows.length.toString()}${researchText.stockCountUnit}`,
  );
  return parsed.kind === "ok" ? parsed.value : undefined;
};

type ComparisonContextProps = {
  readonly visibleRows: readonly QuantComparisonRowView[];
  readonly entries: readonly ResearchEntryView[];
  readonly citations: readonly ResearchSource[];
  readonly open: (symbol: EntityId) => void;
  readonly reveal: (number: EntityId) => void;
  readonly onOpenLink: (url: ExternalUrl) => void;
};

const CandidateTablesSection = (
  props: ComparisonContextProps & {
    readonly candidateRows: readonly QuantComparisonRowView[];
    readonly heldRows: readonly QuantComparisonRowView[];
  },
): ReactElement => {
  const focus = selectFocusCandidates(props.candidateRows);
  const extraEntries = filterUnmatchedEntries(props.entries, focus.items);
  const lead = (
    <CandidateFocusPanel
      key="lead"
      focus={focus}
      entries={props.entries}
      citations={props.citations}
      open={props.open}
      reveal={props.reveal}
      onOpenLink={props.onOpenLink}
    />
  );
  const table = (
    <ComparisonTable
      key="table"
      rows={props.candidateRows}
      caption={researchText.comparisonCaption}
      open={props.open}
    />
  );
  return (
    <Stack gap="space-3">
      {focus.kind === "recommended" ? (
        <Stack gap="space-3">{[lead, <Divider key="divider" />, table]}</Stack>
      ) : (
        <Stack gap="space-1">{[lead, table]}</Stack>
      )}
      <FiscalFootnote rows={props.visibleRows} />
      {props.heldRows.length > 0 ? (
        <Disclosure
          title={researchText.heldBaselineToggle}
          detail={formatStockCount(props.heldRows)}
        >
          <ComparisonTable
            rows={props.heldRows}
            caption={researchText.heldComparisonCaption}
            open={props.open}
          />
        </Disclosure>
      ) : (
        []
      )}
      <CandidateExtraEntries
        entries={extraEntries}
        citations={props.citations}
        open={props.open}
        reveal={props.reveal}
        onOpenLink={props.onOpenLink}
      />
    </Stack>
  );
};

const HeldOnlySection = (
  props: ComparisonContextProps & {
    readonly heldRows: readonly QuantComparisonRowView[];
  },
): ReactElement => (
  <Stack gap="space-3">
    <Text variant="body-sm" tone="ink-muted">
      {researchText.heldOnlyNotice}
    </Text>
    <ComparisonTable
      rows={props.heldRows}
      caption={researchText.heldComparisonCaption}
      open={props.open}
    />
    <FiscalFootnote rows={props.visibleRows} />
    <CandidateExtraEntries
      entries={props.entries}
      citations={props.citations}
      open={props.open}
      reveal={props.reveal}
      onOpenLink={props.onOpenLink}
    />
  </Stack>
);

const ComparisonBody = (props: ComparisonContextProps): ReactElement => {
  if (props.visibleRows.length === 0)
    return (
      <Text variant="body-sm" tone="ink-muted">
        {researchText.filteredMarketEmpty}
      </Text>
    );
  const { candidateRows, heldRows } = partitionComparisonRows(
    props.visibleRows,
  );
  if (candidateRows.length > 0)
    return (
      <CandidateTablesSection
        visibleRows={props.visibleRows}
        candidateRows={candidateRows}
        heldRows={heldRows}
        entries={props.entries}
        citations={props.citations}
        open={props.open}
        reveal={props.reveal}
        onOpenLink={props.onOpenLink}
      />
    );
  return (
    <HeldOnlySection
      visibleRows={props.visibleRows}
      heldRows={heldRows}
      entries={props.entries}
      citations={props.citations}
      open={props.open}
      reveal={props.reveal}
      onOpenLink={props.onOpenLink}
    />
  );
};

const noop = (): void => undefined;

export const ComparisonPanel = (props: {
  readonly rows: readonly QuantComparisonRowView[];
  readonly selectedMarket: MarketFilter;
  readonly onSelectMarket: (market: MarketFilter) => void;
  readonly open: (symbol: EntityId) => void;
  readonly entries?: readonly ResearchEntryView[];
  readonly citations?: readonly ResearchSource[];
  readonly reveal?: (number: EntityId) => void;
  readonly onOpenLink?: (url: ExternalUrl) => void;
}): ReactElement => {
  const visibleRows =
    props.selectedMarket === "all"
      ? props.rows
      : props.rows.filter((row) => row.market === props.selectedMarket);
  const visibleEntries = filterEntriesByMarket(
    props.entries ?? [],
    props.rows,
    props.selectedMarket,
  );
  return (
    <Stack gap="space-2">
      {marketFilterBar(props.selectedMarket, props.onSelectMarket)}
      <ComparisonBody
        visibleRows={visibleRows}
        entries={visibleEntries}
        citations={props.citations ?? []}
        open={props.open}
        reveal={props.reveal ?? noop}
        onOpenLink={props.onOpenLink ?? noop}
      />
    </Stack>
  );
};
