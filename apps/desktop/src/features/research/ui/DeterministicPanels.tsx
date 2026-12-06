import type { ReactElement } from "react";
import {
  Badge,
  Button,
  DataText,
  Disclosure,
  Inline,
  Stack,
  Table,
  Text,
} from "../../../shared/ds";
import type {
  LayerBadgeToneView,
  QuantComparisonRowView,
  ResearchLayerCardView,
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

const layerBadgeText = (tone: LayerBadgeToneView): UiText => {
  switch (tone) {
    case "primary":
      return researchText.layerPrimaryBadge;
    case "neutral":
      return researchText.layerNeutralBadge;
    case "alert":
      return researchText.layerAlertBadge;
  }
};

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

export const LayerCards = (props: {
  readonly cards: readonly ResearchLayerCardView[];
}): ReactElement => (
  <Stack gap="space-2">
    {props.cards.map((card) => (
      <Stack key={card.headline} gap="space-2">
        <Inline gap="space-2" align="center" wrap="wrap">
          <Badge tone={card.tone}>{layerBadgeText(card.tone)}</Badge>
          {card.badgeLabel.length === 0 ? (
            []
          ) : (
            <DataText value={card.badgeLabel} />
          )}
          <DataText value={card.headline} variant="emphasis" />
        </Inline>
        {card.metrics.length === 0 ? (
          []
        ) : (
          <Stack gap="space-1">
            {card.metrics.map((metric) => (
              <DataText key={metric} value={metric} />
            ))}
          </Stack>
        )}
        <Disclosure title={researchText.layerDetailsToggle}>
          <Stack gap="space-2">
            <Stack gap="space-1">
              <Text variant="label" tone="ink-muted">
                {researchText.counterScenarioLabel}
              </Text>
              <DataText value={card.counterargument} />
            </Stack>
            <Stack gap="space-1">
              <Text variant="label" tone="ink-muted">
                {researchText.revisitTriggerLabel}
              </Text>
              <DataText value={card.revisitTrigger} />
            </Stack>
          </Stack>
        </Disclosure>
      </Stack>
    ))}
  </Stack>
);

const ComparisonReviewCell = (props: {
  readonly row: QuantComparisonRowView;
}): ReactElement => {
  const tierInfo = tierBadgeProps(props.row.tier);
  return (
    <Stack gap="space-1">
      <Inline gap="space-1" align="center" wrap="wrap">
        <Badge tone={tierInfo.tone}>{tierInfo.label}</Badge>
        {props.row.swapHint === "considerSwap" ? (
          <Badge tone="primary">{researchText.swapHintBadge}</Badge>
        ) : (
          []
        )}
      </Inline>
      {props.row.cautionSummary === null ? (
        []
      ) : (
        <DataText value={props.row.cautionSummary} />
      )}
    </Stack>
  );
};

const ComparisonRowItem = (props: {
  readonly row: QuantComparisonRowView;
  readonly open: (symbol: EntityId) => void;
}): ReactElement => (
  <TableRow>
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
    <TableCell align="end">
      <DataText value={props.row.totalScore} variant="emphasis" />
    </TableCell>
    <TableCell align="end">
      <DataText value={props.row.qualityScore} />
    </TableCell>
    <TableCell align="end">
      <DataText value={props.row.valueScore} />
    </TableCell>
    <TableCell align="end">
      <DataText value={props.row.growthScore} />
    </TableCell>
    <TableCell align="end">
      <DataText value={props.row.momentumScore} />
    </TableCell>
    <TableCell>
      <ComparisonReviewCell row={props.row} />
    </TableCell>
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
