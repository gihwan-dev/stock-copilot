import type { ReactElement } from "react";
import {
  Badge,
  Button,
  DataText,
  Inline,
  Stack,
  Table,
  Text,
} from "../../../shared/ds";
import type {
  CandidateMarketView,
  ComparisonDataView,
  QuantComparisonRowView,
  QuantScoresView,
} from "../../../shared/ipc";
import { parseFreeText, type EntityId, type UiText } from "../../../shared/lib";
import { researchText } from "../messages";
import { ScoredReviewCell, missingDataLabels } from "./ComparisonReviewCells";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

export type MarketFilter = "all" | CandidateMarketView;

const marketFilters: readonly MarketFilter[] = ["all", "kr", "us"];

export const ResearchInstrumentAction = (props: {
  readonly symbol: EntityId;
  readonly open: (symbol: EntityId) => void;
}): ReactElement => (
  <Button
    size="control-height-sm"
    onClick={(): void => {
      props.open(props.symbol);
    }}
  >
    {researchText.detail}
  </Button>
);

const marketLabel = (market: MarketFilter): UiText => {
  switch (market) {
    case "all":
      return researchText.marketAll;
    case "kr":
      return researchText.marketKr;
    case "us":
      return researchText.marketUs;
  }
};

const countForMarket = (
  market: MarketFilter,
  rows: readonly QuantComparisonRowView[],
): readonly ReactElement[] => {
  const total =
    market === "all"
      ? rows.length
      : rows.filter((row) => row.market === market).length;
  const parsed = parseFreeText(`(${total.toString()})`);
  return parsed.kind === "ok"
    ? [<DataText key="count" value={parsed.value} variant="caption" />]
    : [];
};

const MarketFilterBar = (props: {
  readonly rows: readonly QuantComparisonRowView[];
  readonly selectedMarket: MarketFilter;
  readonly onSelectMarket: (market: MarketFilter) => void;
}): ReactElement => (
  <Inline gap="space-2" align="center" justify="between" wrap="wrap">
    <Text variant="body-sm" tone="ink-muted">
      {researchText.comparisonCaption}
    </Text>
    <Inline gap="space-2" align="center" wrap="wrap">
      {marketFilters.map((market) => (
        <Inline key={market} gap="space-1" align="center" wrap="nowrap">
          <Button
            size="control-height-sm"
            variant={props.selectedMarket === market ? "primary" : "secondary"}
            onClick={(): void => {
              props.onSelectMarket(market);
            }}
          >
            {marketLabel(market)}
          </Button>
          {countForMarket(market, props.rows)}
        </Inline>
      ))}
    </Inline>
  </Inline>
);

const rowHeader = (
  row: QuantComparisonRowView,
  open: (symbol: EntityId) => void,
): ReactElement => (
  <TableRowHeader key="instrument" wrap="nowrap">
    <Inline gap="space-2" align="center" wrap="nowrap">
      <Badge tone={row.role === "held" ? "neutral" : "primary"}>
        {row.role === "held"
          ? researchText.roleHeld
          : researchText.roleCandidate}
      </Badge>
      <Badge tone="neutral">{marketLabel(row.market)}</Badge>
      <DataText value={row.displayName} variant="emphasis" />
      <DataText value={row.symbol} variant="code" />
      {row.detail === "available" ? (
        <ResearchInstrumentAction symbol={row.symbol} open={open} />
      ) : (
        []
      )}
    </Inline>
  </TableRowHeader>
);

const scoredCells = (scores: QuantScoresView): readonly ReactElement[] => [
  <TableCell key="total" align="end">
    <DataText value={scores.totalScore} variant="emphasis" />
  </TableCell>,
  <TableCell key="quality" align="end">
    <DataText value={scores.qualityScore} />
  </TableCell>,
  <TableCell key="value" align="end">
    <DataText value={scores.valueScore} />
  </TableCell>,
  <TableCell key="growth" align="end">
    <DataText value={scores.growthScore} />
  </TableCell>,
  <TableCell key="momentum" align="end">
    <DataText value={scores.momentumScore} />
  </TableCell>,
  <TableCell key="review" wrap="wrap">
    <ScoredReviewCell scores={scores} />
  </TableCell>,
];

const emptyScoreCell = (
  slot: "total" | "quality" | "value" | "growth" | "momentum",
): ReactElement => (
  <TableCell key={slot} align="end">
    <Text as="span" variant="body-sm" tone="ink-muted">
      {researchText.scoreEmpty}
    </Text>
  </TableCell>
);

const missingCells = (data: ComparisonDataView): readonly ReactElement[] => [
  emptyScoreCell("total"),
  emptyScoreCell("quality"),
  emptyScoreCell("value"),
  emptyScoreCell("growth"),
  emptyScoreCell("momentum"),
  <TableCell key="review" wrap="wrap">
    <Inline gap="space-2" align="center" wrap="wrap">
      <Badge tone="neutral">{researchText.noData}</Badge>
      <Text as="span" variant="body-sm" tone="ink-muted">
        {missingDataLabels[data]}
      </Text>
    </Inline>
  </TableCell>,
];

const ComparisonGrid = (props: {
  readonly rows: readonly QuantComparisonRowView[];
  readonly open: (symbol: EntityId) => void;
}): ReactElement => (
  <TableRoot dense="dense">
    <TableHead>
      <TableRow>
        <TableHeader>{researchText.colInstrument}</TableHeader>
        <TableHeader align="end">{researchText.colTotal}</TableHeader>
        <TableHeader align="end">{researchText.colQuality}</TableHeader>
        <TableHeader align="end">{researchText.colValue}</TableHeader>
        <TableHeader align="end">{researchText.colGrowth}</TableHeader>
        <TableHeader align="end">{researchText.colMomentum}</TableHeader>
        <TableHeader>{researchText.colReview}</TableHeader>
      </TableRow>
    </TableHead>
    <TableBody>
      {props.rows.map((row) => (
        <TableRow
          key={row.symbol}
          context={{ label: row.displayName, scopeKind: "item" }}
        >
          {[
            rowHeader(row, props.open),
            ...(row.scores === null
              ? missingCells(row.data)
              : scoredCells(row.scores)),
          ]}
        </TableRow>
      ))}
    </TableBody>
  </TableRoot>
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
      <MarketFilterBar
        rows={props.rows}
        selectedMarket={props.selectedMarket}
        onSelectMarket={props.onSelectMarket}
      />
      {visibleRows.length === 0 ? (
        <Text variant="body-sm" tone="ink-muted">
          {researchText.filteredMarketEmpty}
        </Text>
      ) : (
        <ComparisonGrid rows={visibleRows} open={props.open} />
      )}
    </Stack>
  );
};
