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
  CautionCodeView,
  ComparisonDataView,
  LayerBadgeToneView,
  QuantComparisonRowView,
  QuantScoresView,
  ReviewTierView,
} from "../../../shared/ipc";
import type { EntityId, UiText } from "../../../shared/lib";
import { researchText } from "../messages";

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

const cautionLabels = {
  insufficientData: researchText.cautionInsufficientData,
  marketWarning: researchText.cautionMarketWarning,
  lowLiquidity: researchText.cautionLowLiquidity,
  financialDistress: researchText.cautionFinancialDistress,
  creditOverheat: researchText.cautionCreditOverheat,
  excessiveDilution: researchText.cautionExcessiveDilution,
  earningsIllusion: researchText.cautionEarningsIllusion,
  weakQuality: researchText.cautionWeakQuality,
  operatingCashLoss: researchText.cautionOperatingCashLoss,
  overvalued: researchText.cautionOvervalued,
  shortTermOverheated: researchText.cautionShortTermOverheated,
  highCreditOrShort: researchText.cautionHighCreditOrShort,
  dilutionWarning: researchText.cautionDilutionWarning,
  brokenTrend: researchText.cautionBrokenTrend,
} as const satisfies Record<CautionCodeView, UiText>;

const missingDataLabels = {
  scored: researchText.dataFetchFailed,
  fetchFailed: researchText.dataFetchFailed,
  keyMissing: researchText.dataKeyMissing,
  noFinancials: researchText.dataNoFinancials,
  notCollected: researchText.dataNotCollected,
  shortHistory: researchText.dataShortHistory,
  deferred: researchText.dataDeferred,
} as const satisfies Record<ComparisonDataView, UiText>;

const tierBadgeProps = (
  tier: ReviewTierView,
): { readonly label: UiText; readonly tone: LayerBadgeToneView } => {
  switch (tier) {
    case "priorityReview":
      return { label: researchText.tierPriorityReview, tone: "primary" };
    case "watchPending":
      return { label: researchText.tierWatchPending, tone: "neutral" };
    case "cautionNeeded":
      return { label: researchText.tierCautionNeeded, tone: "alert" };
  }
};

const ScoredReviewCell = (props: {
  readonly scores: QuantScoresView;
}): ReactElement => {
  const tierInfo = tierBadgeProps(props.scores.tier);
  return (
    <Stack gap="space-1">
      <Inline gap="space-1" align="center" wrap="nowrap">
        <Badge tone={tierInfo.tone}>{tierInfo.label}</Badge>
        {props.scores.swapHint === "considerSwap" ? (
          <Badge tone="primary">{researchText.swapHintBadge}</Badge>
        ) : (
          []
        )}
      </Inline>
      <Inline gap="space-2" align="center" wrap="nowrap">
        {props.scores.caution === null ? (
          []
        ) : (
          <Text as="span" variant="body-sm">
            {cautionLabels[props.scores.caution]}
          </Text>
        )}
        <Inline gap="space-1" align="center" wrap="nowrap">
          <Text as="span" variant="caption" tone="ink-muted">
            {researchText.fiscalYearPrefix}
          </Text>
          <DataText value={props.scores.fiscalYear} variant="caption" />
          <Text as="span" variant="caption" tone="ink-muted">
            {researchText.fiscalYearSuffix}
          </Text>
        </Inline>
      </Inline>
    </Stack>
  );
};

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
  <TableCell key="review" wrap="nowrap">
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
  <TableCell key="review" wrap="nowrap">
    <Inline gap="space-2" align="center" wrap="nowrap">
      <Badge tone="neutral">{researchText.noData}</Badge>
      <Text as="span" variant="body-sm" tone="ink-muted">
        {missingDataLabels[data]}
      </Text>
    </Inline>
  </TableCell>,
];

export const ComparisonTable = (props: {
  readonly rows: readonly QuantComparisonRowView[];
  readonly open: (symbol: EntityId) => void;
}): ReactElement => (
  <TableRoot caption={researchText.comparisonCaption} dense="dense">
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
