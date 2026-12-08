import type { ReactElement } from "react";
import { Badge, DataText, Inline, Stack, Text } from "../../../shared/ds";
import type {
  CautionCodeView,
  ComparisonDataView,
  LayerBadgeToneView,
  QuantComparisonRowView,
  QuantScoresView,
  RecommendationGradeView,
  ReviewTierView,
} from "../../../shared/ipc";
import type { UiText } from "../../../shared/lib";
import { researchText } from "../messages";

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

export const missingDataLabels = {
  scored: researchText.dataFetchFailed,
  fetchFailed: researchText.dataFetchFailed,
  keyMissing: researchText.dataKeyMissing,
  secContactMissing: researchText.dataSecContactMissing,
  noFinancials: researchText.dataNoFinancials,
  notCollected: researchText.dataNotCollected,
  shortHistory: researchText.dataShortHistory,
  deferred: researchText.dataDeferred,
} as const satisfies Record<ComparisonDataView, UiText>;

const tierLabel = (tier: ReviewTierView): UiText => {
  switch (tier) {
    case "priorityReview":
      return researchText.tierPriorityReview;
    case "watchPending":
      return researchText.tierWatchPending;
    case "cautionNeeded":
      return researchText.tierCautionNeeded;
  }
};

const gradeBadgeProps = (
  grade: RecommendationGradeView,
): {
  readonly label: UiText;
  readonly tone: LayerBadgeToneView;
  readonly outline?: "visible";
} => {
  switch (grade) {
    case "strongRecommend":
      return { label: researchText.gradeStrongRecommend, tone: "primary" };
    case "positiveReview":
      return { label: researchText.gradePositiveReview, tone: "primary" };
    case "neutralWatch":
      return { label: researchText.gradeNeutralWatch, tone: "neutral" };
    case "cautiousHold":
      return { label: researchText.gradeCautiousHold, tone: "alert" };
    case "avoid":
      return {
        label: researchText.gradeAvoid,
        tone: "alert",
        outline: "visible",
      };
  }
};

const GradeBadge = (props: {
  readonly grade: RecommendationGradeView;
}): ReactElement => {
  const info = gradeBadgeProps(props.grade);
  return info.outline === "visible" ? (
    <Badge tone={info.tone} outline="visible">
      {info.label}
    </Badge>
  ) : (
    <Badge tone={info.tone}>{info.label}</Badge>
  );
};

const relativeStrengthNote = (
  role: QuantComparisonRowView["role"],
  scores: QuantScoresView,
): ReactElement =>
  role === "held" || scores.vsWeakestHolding === null ? (
    <Inline gap="space-1" align="center" wrap="nowrap">
      <Text as="span" variant="caption" tone="ink-muted">
        {researchText.percentilePrefix}
      </Text>
      <DataText value={scores.percentileRank} variant="caption" />
      <Text as="span" variant="caption" tone="ink-muted">
        {researchText.percentileSuffix}
      </Text>
    </Inline>
  ) : (
    <Inline gap="space-1" align="center" wrap="nowrap">
      <Text as="span" variant="caption" tone="ink-muted">
        {researchText.vsWeakestPrefix}
      </Text>
      <DataText value={scores.vsWeakestHolding} variant="caption" />
      <Text as="span" variant="caption" tone="ink-muted">
        {researchText.vsWeakestSuffix}
      </Text>
    </Inline>
  );

export const ScoredReviewCell = (props: {
  readonly role: QuantComparisonRowView["role"];
  readonly scores: QuantScoresView;
}): ReactElement => (
  <Stack gap="space-1">
    <Inline gap="space-2" align="center" wrap="nowrap">
      <Inline gap="space-1" align="center" wrap="nowrap">
        <GradeBadge grade={props.scores.grade} />
        <Text as="span" variant="caption" tone="ink-muted">
          {tierLabel(props.scores.tier)}
        </Text>
      </Inline>
      {props.scores.swapHint === "considerSwap" ? (
        <Badge tone="primary">{researchText.swapHintBadge}</Badge>
      ) : (
        []
      )}
      {relativeStrengthNote(props.role, props.scores)}
    </Inline>
    <Inline gap="space-2" align="center" wrap="nowrap">
      {props.scores.caution === null ? (
        []
      ) : (
        <Inline gap="space-1" align="center" wrap="nowrap">
          <Text as="span" variant="body-sm">
            {cautionLabels[props.scores.caution]}
          </Text>
        </Inline>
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
