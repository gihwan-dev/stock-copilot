import type { ReactElement } from "react";
import {
  Badge,
  DataText,
  Disclosure,
  Divider,
  Inline,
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
  parseFreeText,
  type EntityId,
  type ExternalUrl,
  type FreeText,
  type UiText,
} from "../../../shared/lib";
import { researchText } from "../messages";
import {
  hasPositiveDelta,
  matchEntryForRow,
  type selectFocusCandidates,
  topTwoFactors,
  type FactorKey,
  type FactorReading,
  type ScoredCandidateRow,
} from "../model/candidate-view";
import { GradeBadge, cautionLabels } from "./ComparisonReviewCells";
import { ReportBody } from "./ReportBody";

const factorLabels = {
  quality: researchText.colQuality,
  value: researchText.colValue,
  growth: researchText.colGrowth,
  momentum: researchText.colMomentum,
} as const satisfies Record<FactorKey, UiText>;

const marketLabel = (market: CandidateMarketView): UiText =>
  market === "us" ? researchText.marketUs : researchText.marketKr;

export const formatSymbolWithMarket = (
  row: QuantComparisonRowView,
): FreeText => {
  const combined = parseFreeText(
    `${row.symbol} ${researchText.metaSeparator} ${marketLabel(row.market)}`,
  );
  if (combined.kind === "ok") return combined.value;
  const fallback = parseFreeText(row.symbol);
  return fallback.kind === "ok" ? fallback.value : row.displayName;
};

const FactorSnippet = (props: {
  readonly factor: FactorReading;
}): ReactElement => (
  <Inline gap="space-1" align="center">
    <Text as="span" variant="caption" tone="ink-muted">
      {factorLabels[props.factor.key]}
    </Text>
    <DataText value={props.factor.score} variant="body-sm" />
  </Inline>
);

const FocusHeader = (props: {
  readonly row: ScoredCandidateRow;
  readonly open: (symbol: EntityId) => void;
}): ReactElement => {
  const { row } = props;
  return (
    <Inline gap="space-2" align="center" justify="between" wrap="wrap">
      <Inline gap="space-2" align="center" wrap="wrap">
        <GradeBadge grade={row.scores.grade} />
        {row.detail === "available" ? (
          <DataText
            value={row.displayName}
            variant="emphasis"
            onPress={(): void => {
              props.open(row.symbol);
            }}
          />
        ) : (
          <DataText value={row.displayName} variant="emphasis" />
        )}
        <DataText value={formatSymbolWithMarket(row)} variant="code" />
      </Inline>
      <Inline gap="space-2" align="center" wrap="wrap">
        {row.scores.swapHint === "considerSwap" ? (
          <Badge tone="neutral">{researchText.swapHintBadge}</Badge>
        ) : (
          []
        )}
        <Inline gap="space-1" align="center">
          <Text as="span" variant="caption" tone="ink-muted">
            {researchText.focusTotalPrefix}
          </Text>
          <DataText value={row.scores.totalScore} variant="emphasis" />
          <Text as="span" variant="caption" tone="ink-muted">
            {researchText.focusTotalSuffix}
          </Text>
        </Inline>
      </Inline>
    </Inline>
  );
};

const FocusMetadata = (props: {
  readonly row: ScoredCandidateRow;
}): ReactElement => {
  const { scores } = props.row;
  const factors = topTwoFactors(scores);
  return (
    <Inline wrap="metadata">
      <FactorSnippet factor={factors.first} />
      <FactorSnippet factor={factors.second} />
      {scores.vsWeakestHolding !== null &&
      hasPositiveDelta(scores.vsWeakestHolding) === "yes" ? (
        <Inline gap="space-1" align="center">
          <DataText value={scores.vsWeakestHolding} variant="caption" />
          <Text as="span" variant="caption" tone="ink-muted">
            {researchText.vsWeakestShortSuffix}
          </Text>
        </Inline>
      ) : (
        []
      )}
      {scores.caution === null ? (
        []
      ) : (
        <Inline gap="space-1" align="center">
          <Text as="span" variant="caption" tone="alert">
            {researchText.focusCautionPrefix}
          </Text>
          <Text as="span" variant="caption" tone="alert">
            {cautionLabels[scores.caution]}
          </Text>
        </Inline>
      )}
    </Inline>
  );
};

const FocusCandidateBlock = (props: {
  readonly row: ScoredCandidateRow;
  readonly entry: ResearchEntryView | undefined;
  readonly citations: readonly ResearchSource[];
  readonly open: (symbol: EntityId) => void;
  readonly reveal: (number: EntityId) => void;
  readonly onOpenLink: (url: ExternalUrl) => void;
}): ReactElement => (
  <Stack
    gap="space-1"
    context={{ label: props.row.displayName, scopeKind: "item" }}
  >
    <FocusHeader row={props.row} open={props.open} />
    <FocusMetadata row={props.row} />
    {props.entry === undefined ? (
      []
    ) : (
      <Disclosure
        title={researchText.focusSummaryToggle}
        detail={props.row.displayName}
      >
        <ReportBody
          body={props.entry.body}
          citations={props.citations}
          onLocalCitation={props.reveal}
          onOpenLink={props.onOpenLink}
        />
      </Disclosure>
    )}
  </Stack>
);

export const CandidateFocusPanel = (props: {
  readonly focus: ReturnType<typeof selectFocusCandidates>;
  readonly entries: readonly ResearchEntryView[];
  readonly citations: readonly ResearchSource[];
  readonly open: (symbol: EntityId) => void;
  readonly reveal: (number: EntityId) => void;
  readonly onOpenLink: (url: ExternalUrl) => void;
}): ReactElement => {
  const { focus } = props;
  if (focus.kind === "unscored")
    return (
      <Text variant="body-sm" tone="ink-muted">
        {researchText.focusUnscoredVerdict}
      </Text>
    );
  if (focus.kind === "watchOnly")
    return (
      <Text variant="body-sm" tone="ink-muted">
        {researchText.focusEmptyVerdict}
      </Text>
    );
  return (
    <Stack
      gap="space-2"
      context={{ label: researchText.focusHeading, scopeKind: "item" }}
    >
      <Text variant="label" tone="ink">
        {researchText.focusHeading}
      </Text>
      {focus.items.flatMap((row, index) => [
        ...(index === 0 ? [] : [<Divider key={`sep-${row.symbol}`} />]),
        <FocusCandidateBlock
          key={row.symbol}
          row={row}
          entry={matchEntryForRow(props.entries, row)}
          citations={props.citations}
          open={props.open}
          reveal={props.reveal}
          onOpenLink={props.onOpenLink}
        />,
      ])}
    </Stack>
  );
};
