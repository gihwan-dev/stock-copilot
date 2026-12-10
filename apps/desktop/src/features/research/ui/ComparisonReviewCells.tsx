import type { ReactElement } from "react";
import { Badge, DataText, Inline, Stack, Text } from "../../../shared/ds";
import type {
  CautionCodeView,
  ComparisonDataView,
  LayerBadgeToneView,
  QuantComparisonRowView,
  QuantScoresView,
  RecommendationGradeView,
} from "../../../shared/ipc";
import type { UiText } from "../../../shared/lib";
import { researchText } from "../messages";
import { hasPositiveDelta } from "../model/candidate-view";

export const cautionLabels = {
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
  financialFormat: researchText.dataFinancialFormat,
  unreadableStatements: researchText.dataUnreadableStatements,
  noShareCount: researchText.dataNoShareCount,
  notCommonShare: researchText.dataNotCommonShare,
  notCollected: researchText.dataNotCollected,
  shortHistory: researchText.dataShortHistory,
  deferred: researchText.dataDeferred,
} as const satisfies Record<ComparisonDataView, UiText>;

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

export const GradeBadge = (props: {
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

const candidateComparisonSignal = (
  role: QuantComparisonRowView["role"],
  scores: QuantScoresView,
): ReactElement | readonly ReactElement[] => {
  if (role !== "candidate") return [];
  if (scores.swapHint === "considerSwap")
    return <Badge tone="primary">{researchText.swapHintBadge}</Badge>;
  if (
    scores.vsWeakestHolding !== null &&
    hasPositiveDelta(scores.vsWeakestHolding) === "yes"
  )
    return (
      <Inline gap="space-1" align="center">
        <DataText value={scores.vsWeakestHolding} variant="caption" />
        <Text as="span" variant="caption" tone="ink-muted">
          {researchText.vsWeakestShortSuffix}
        </Text>
      </Inline>
    );
  return [];
};

export const ScoredReviewCell = (props: {
  readonly role: QuantComparisonRowView["role"];
  readonly scores: QuantScoresView;
}): ReactElement => {
  const head = (
    <Inline gap="space-1" align="center" wrap="wrap">
      <GradeBadge grade={props.scores.grade} />
      {candidateComparisonSignal(props.role, props.scores)}
    </Inline>
  );
  if (props.scores.caution === null) return head;
  return (
    <Stack gap="space-1">
      {head}
      <Text as="span" variant="caption" tone="alert">
        {cautionLabels[props.scores.caution]}
      </Text>
    </Stack>
  );
};
