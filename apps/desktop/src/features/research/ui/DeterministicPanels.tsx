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
  ComparisonDataView,
  QuantComparisonRowView,
  QuantScoresView,
} from "../../../shared/ipc";
import { parseFreeText, type EntityId, type UiText } from "../../../shared/lib";
import { researchText } from "../messages";
import { uniqueFiscalYears } from "../model/candidate-view";
import { formatSymbolWithMarket } from "./CandidateFocusPanel";
import { ScoredReviewCell, missingDataLabels } from "./ComparisonReviewCells";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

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

const rowHeader = (
  row: QuantComparisonRowView,
  open: (symbol: EntityId) => void,
): ReactElement => (
  <TableRowHeader key="instrument" wrap="wrap">
    <Stack gap="space-1">
      {row.detail === "available" ? (
        <DataText
          value={row.displayName}
          variant="emphasis"
          onPress={(): void => {
            open(row.symbol);
          }}
        />
      ) : (
        <DataText value={row.displayName} variant="emphasis" />
      )}
      <DataText value={formatSymbolWithMarket(row)} variant="code" />
    </Stack>
  </TableRowHeader>
);

const scoredCells = (
  role: QuantComparisonRowView["role"],
  scores: QuantScoresView,
): readonly ReactElement[] => [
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
    <ScoredReviewCell role={role} scores={scores} />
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
    <Inline gap="space-1" align="center" wrap="wrap">
      <Badge tone="neutral">{researchText.noData}</Badge>
      <Text as="span" variant="caption" tone="ink-muted">
        {missingDataLabels[data]}
      </Text>
    </Inline>
  </TableCell>,
];

export const ComparisonTable = (props: {
  readonly rows: readonly QuantComparisonRowView[];
  readonly caption?: UiText;
  readonly open: (symbol: EntityId) => void;
}): ReactElement => (
  <TableRoot
    caption={props.caption ?? researchText.comparisonCaption}
    dense="dense"
  >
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
              : scoredCells(row.role, row.scores)),
          ]}
        </TableRow>
      ))}
    </TableBody>
  </TableRoot>
);

export const FiscalFootnote = (props: {
  readonly rows: readonly QuantComparisonRowView[];
}): ReactElement => {
  const years = uniqueFiscalYears(props.rows);
  const parsed =
    years.length === 0
      ? undefined
      : parseFreeText(
          `${researchText.fiscalFootnotePrefix}${years.join("·")}${researchText.fiscalFootnoteSuffix}`,
        );
  return parsed?.kind === "ok" ? (
    <DataText value={parsed.value} variant="caption" />
  ) : (
    <Text variant="caption" tone="ink-muted">
      {researchText.fiscalFootnoteGeneric}
    </Text>
  );
};
