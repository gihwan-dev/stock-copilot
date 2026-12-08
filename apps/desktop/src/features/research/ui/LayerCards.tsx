import type { ReactElement } from "react";
import {
  Badge,
  DataText,
  Disclosure,
  Inline,
  Stack,
  Text,
} from "../../../shared/ds";
import type {
  LayerBadgeToneView,
  LayerStatusView,
  MacroFactorKindView,
  MacroFactorView,
  ResearchLayerCardView,
} from "../../../shared/ipc";
import type { UiText } from "../../../shared/lib";
import { researchText } from "../messages";

type LayerCopy = {
  readonly badge: UiText;
  readonly tone: LayerBadgeToneView;
  readonly headline: UiText;
  readonly counter: UiText | null;
  readonly revisit: UiText | null;
};

const macroDetails = {
  counter: researchText.macroCounter,
  revisit: researchText.macroRevisit,
} as const;

const holdingsDetails = {
  counter: researchText.holdingsCounter,
  revisit: researchText.holdingsRevisit,
} as const;

const noDetails = { counter: null, revisit: null } as const;

const layerCopies = {
  macroTailwind: {
    badge: researchText.macroTailwindBadge,
    tone: "primary",
    headline: researchText.macroTailwindHeadline,
    ...macroDetails,
  },
  macroNeutral: {
    badge: researchText.macroNeutralBadge,
    tone: "neutral",
    headline: researchText.macroNeutralHeadline,
    ...macroDetails,
  },
  macroHeadwind: {
    badge: researchText.macroHeadwindBadge,
    tone: "alert",
    headline: researchText.macroHeadwindHeadline,
    ...macroDetails,
  },
  macroKeyMissing: {
    badge: researchText.macroKeyMissingBadge,
    tone: "neutral",
    headline: researchText.macroKeyMissingHeadline,
    ...noDetails,
  },
  macroUnavailable: {
    badge: researchText.macroUnavailableBadge,
    tone: "alert",
    headline: researchText.macroUnavailableHeadline,
    ...noDetails,
  },
  disclosureReview: {
    badge: researchText.disclosureReviewBadge,
    tone: "primary",
    headline: researchText.disclosureReviewHeadline,
    ...holdingsDetails,
  },
  noDisclosure: {
    badge: researchText.noDisclosureBadge,
    tone: "neutral",
    headline: researchText.noDisclosureHeadline,
    ...holdingsDetails,
  },
} as const satisfies Record<LayerStatusView, LayerCopy>;

const factorLabels = {
  longRate: researchText.factorLongRate,
  usdKrw: researchText.factorUsdKrw,
  oilPrice: researchText.factorOilPrice,
  volatility: researchText.factorVolatility,
} as const satisfies Record<MacroFactorKindView, UiText>;

const FactorLine = (props: {
  readonly factor: MacroFactorView;
}): ReactElement => (
  <Inline gap="space-1" align="center" wrap="wrap">
    <Text variant="body-sm" tone="ink-muted">
      {factorLabels[props.factor.kind]}
    </Text>
    <DataText value={props.factor.latest} variant="emphasis" />
    <Text variant="body-sm" tone="ink-muted">
      {researchText.factorZScoreLabel}
    </Text>
    <DataText value={props.factor.zScore} />
    <Text variant="caption" tone="ink-muted">
      {researchText.factorAsOfLabel}
    </Text>
    <DataText value={props.factor.asOf} variant="caption" />
  </Inline>
);

const LayerDetails = (props: { readonly copy: LayerCopy }): ReactElement =>
  props.copy.counter === null || props.copy.revisit === null ? (
    <>{[]}</>
  ) : (
    <Disclosure title={researchText.layerDetailsToggle}>
      <Stack gap="space-2">
        <Stack gap="space-1">
          <Text variant="label" tone="ink-muted">
            {researchText.counterScenarioLabel}
          </Text>
          <Text variant="body-sm">{props.copy.counter}</Text>
        </Stack>
        <Stack gap="space-1">
          <Text variant="label" tone="ink-muted">
            {researchText.revisitTriggerLabel}
          </Text>
          <Text variant="body-sm">{props.copy.revisit}</Text>
        </Stack>
      </Stack>
    </Disclosure>
  );

const LayerCard = (props: {
  readonly card: ResearchLayerCardView;
}): ReactElement => {
  const copy: LayerCopy = layerCopies[props.card.status];
  return (
    <Stack gap="space-2" context={{ label: copy.badge, scopeKind: "item" }}>
      <Inline gap="space-2" align="center" wrap="wrap">
        <Badge tone={copy.tone}>{copy.badge}</Badge>
        <Text variant="body-sm" tone="ink-muted">
          {researchText.heldCountPrefix}
        </Text>
        <DataText value={props.card.heldCount} />
        <Text variant="body-sm" tone="ink-muted">
          {researchText.heldCountSuffix}
        </Text>
      </Inline>
      <Text variant="body">{copy.headline}</Text>
      {props.card.factors.length === 0 ? (
        []
      ) : (
        <Stack gap="space-1">
          {props.card.factors.map((factor) => (
            <FactorLine key={factor.kind} factor={factor} />
          ))}
        </Stack>
      )}
      {props.card.metrics.length === 0 ? (
        []
      ) : (
        <Stack gap="space-1">
          {props.card.metrics.map((metric) => (
            <DataText key={metric} value={metric} />
          ))}
        </Stack>
      )}
      <LayerDetails copy={copy} />
    </Stack>
  );
};

export const LayerCards = (props: {
  readonly cards: readonly ResearchLayerCardView[];
}): ReactElement => (
  <Stack gap="space-2">
    {props.cards.map((card) => (
      <LayerCard key={card.status} card={card} />
    ))}
  </Stack>
);
