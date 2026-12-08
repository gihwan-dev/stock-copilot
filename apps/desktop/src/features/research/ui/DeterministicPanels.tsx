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
      <Inline gap="space-1" align="center" wrap="wrap">
        <Badge tone={tierInfo.tone}>{tierInfo.label}</Badge>
        {props.scores.swapHint === "considerSwap" ? (
          <Badge tone="primary">{researchText.swapHintBadge}</Badge>
        ) : (
          []
        )}
      </Inline>
      {props.scores.caution === null ? (
        []
      ) : (
        <Text variant="body-sm">{cautionLabels[props.scores.caution]}</Text>
      )}
      <Inline gap="space-1" align="center">
        <Text variant="caption" tone="ink-muted">
          {researchText.fiscalYearPrefix}
        </Text>
        <DataText value={props.scores.fiscalYear} variant="caption" />
        <Text variant="caption" tone="ink-muted">
          {researchText.fiscalYearSuffix}
        </Text>
      </Inline>
    </Stack>
  );
};

const RowHeader = (props: {
  readonly row: QuantComparisonRowView;
  readonly open: (symbol: EntityId) => void;
}): ReactElement => (
  <TableRowHeader>
    <Stack gap="space-1">
      <Inline gap="space-1" align="center" wrap="wrap">
        <Badge tone={props.row.role === "held" ? "neutral" : "primary"}>
          {props.row.role === "held"
            ? researchText.roleHeld
            : researchText.roleCandidate}
        </Badge>
        <DataText value={props.row.displayName} variant="emphasis" />
        <DataText value={props.row.symbol} variant="code" />
      </Inline>
      {props.row.detail === "available" ? (
        <Inline gap="space-1" align="center">
          <ResearchInstrumentAction
            symbol={props.row.symbol}
            open={props.open}
          />
        </Inline>
      ) : (
        []
      )}
    </Stack>
  </TableRowHeader>
);

const ScoredCells = (props: {
  readonly scores: QuantScoresView;
}): ReactElement => (
  <>
    <TableCell align="end">
      <DataText value={props.scores.totalScore} variant="emphasis" />
    </TableCell>
    <TableCell align="end">
      <DataText value={props.scores.qualityScore} />
    </TableCell>
    <TableCell align="end">
      <DataText value={props.scores.valueScore} />
    </TableCell>
    <TableCell align="end">
      <DataText value={props.scores.growthScore} />
    </TableCell>
    <TableCell align="end">
      <DataText value={props.scores.momentumScore} />
    </TableCell>
    <TableCell>
      <ScoredReviewCell scores={props.scores} />
    </TableCell>
  </>
);

const MissingCells = (props: {
  readonly data: ComparisonDataView;
}): ReactElement => (
  <>
    <TableCell align="end">{researchText.noData}</TableCell>
    <TableCell align="end" />
    <TableCell align="end" />
    <TableCell align="end" />
    <TableCell align="end" />
    <TableCell>
      <Text variant="body-sm" tone="ink-muted">
        {missingDataLabels[props.data]}
      </Text>
    </TableCell>
  </>
);

const ComparisonRowItem = (props: {
  readonly row: QuantComparisonRowView;
  readonly open: (symbol: EntityId) => void;
}): ReactElement => (
  <TableRow context={{ label: props.row.displayName, scopeKind: "item" }}>
    <RowHeader row={props.row} open={props.open} />
    {props.row.scores === null ? (
      <MissingCells data={props.row.data} />
    ) : (
      <ScoredCells scores={props.row.scores} />
    )}
  </TableRow>
);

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
        <ComparisonRowItem key={row.symbol} row={row} open={props.open} />
      ))}
    </TableBody>
  </TableRoot>
);
