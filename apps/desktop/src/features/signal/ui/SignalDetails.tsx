import type { ReactElement } from "react";
import {
  Badge,
  DataText,
  Disclosure,
  Inline,
  Money,
  Percent,
  Probability,
  Quantity,
  Stack,
  Text,
} from "../../../shared/ds";
import type {
  SignalCardView,
  SignalSource,
  SignalSourceKind,
} from "../../../shared/ipc";
import type { UiText } from "../../../shared/lib";
import { signalText, type SignalMessageKey } from "../messages";
import { countedSources, sourceNotice } from "../model/signals";

const sourceKeys = {
  web: "sourceWeb",
  news: "sourceNews",
  disclosure: "sourceDisclosure",
} as const satisfies Record<
  Exclude<SignalSourceKind, "tool">,
  SignalMessageKey
>;

type SignalBasisView = NonNullable<SignalCardView["basis"]>;

type BuyConditionKind = Extract<
  SignalBasisView,
  { readonly kind: "conditions" }
>["conditions"][0];

const conditionKeys = {
  close_above_long_average: "conditionCloseAboveLongAverage",
  short_average_above_long: "conditionShortAverageAboveLong",
  near_year_high: "conditionNearYearHigh",
  index_outperformance: "conditionIndexOutperformance",
  squeeze_breakout: "conditionSqueezeBreakout",
  no_risk_disclosure: "conditionNoRiskDisclosure",
} as const satisfies Record<BuyConditionKind, SignalMessageKey>;

const Fact = (props: {
  readonly label: UiText;
  readonly children: ReactElement;
}): ReactElement => (
  <Inline gap="space-2" align="center" wrap="wrap">
    <Text variant="caption" tone="ink-muted">
      {props.label}
    </Text>
    {props.children}
  </Inline>
);

const Sizing = (props: {
  readonly sizing: SignalCardView["sizing"];
}): ReactElement => {
  switch (props.sizing.kind) {
    case "pending":
      return (
        <Text variant="body-sm" tone="ink-muted">
          {signalText("sizingPending", "ko")}
        </Text>
      );
    case "zero":
      return <DataText value={props.sizing.reason} variant="body-sm" />;
    case "sized":
      return (
        <Inline gap="space-3" align="center" wrap="wrap">
          <Fact label={signalText("quantity", "ko")}>
            <Quantity value={props.sizing.quantity} />
          </Fact>
          <Fact label={signalText("amount", "ko")}>
            <Money value={props.sizing.amount} />
          </Fact>
        </Inline>
      );
  }
};

const ProbabilityFacts = (props: {
  readonly card: SignalCardView;
}): ReactElement => (
  <Inline gap="space-3" align="center" wrap="wrap">
    <Fact label={signalText("trackedProbability", "ko")}>
      <Probability value={props.card.trackedProbability} />
    </Fact>
    <Fact label={signalText("threshold", "ko")}>
      <Probability value={props.card.threshold} />
    </Fact>
  </Inline>
);

const BasisFacts = (props: {
  readonly card: SignalCardView;
  readonly basis: SignalBasisView;
}): ReactElement => {
  switch (props.basis.kind) {
    case "probability":
      return <ProbabilityFacts card={props.card} />;
    case "conditions":
      return (
        <Stack gap="space-1">
          <Text variant="caption" tone="ink-muted">
            {signalText("metConditions", "ko")}
          </Text>
          <Text variant="body-sm">{signalText("allConditionsMet", "ko")}</Text>
          {props.basis.conditions.map((condition): ReactElement => (
            <Text key={condition} variant="body-sm">
              {signalText(conditionKeys[condition], "ko")}
            </Text>
          ))}
        </Stack>
      );
    case "trailing-stop":
      return (
        <Fact label={signalText("trailingStopLine", "ko")}>
          <Money value={props.basis.line} />
        </Fact>
      );
  }
};

export const KeyFacts = (props: {
  readonly card: SignalCardView;
}): ReactElement => (
  <Stack gap="space-2">
    <Sizing sizing={props.card.sizing} />
    <BasisFacts
      card={props.card}
      basis={props.card.basis ?? { kind: "probability" }}
    />
  </Stack>
);

export const Facts = (props: {
  readonly card: SignalCardView;
}): ReactElement => (
  <Disclosure title={signalText("factsTitle", "ko")} defaultOpen="closed">
    <Stack gap="space-1">
      <Fact label={signalText("price", "ko")}>
        {props.card.price === undefined ? (
          <Text variant="body-sm">{signalText("priceUnknown", "ko")}</Text>
        ) : (
          <Money value={props.card.price} />
        )}
      </Fact>
      {props.card.sizing.kind !== "sized" ? (
        <Stack gap="space-1">{[]}</Stack>
      ) : (
        <Stack gap="space-1">
          <Fact label={signalText("costs", "ko")}>
            <Money value={props.card.sizing.costs} />
          </Fact>
          <Fact label={signalText("weightAfter", "ko")}>
            <Percent value={props.card.sizing.weightAfter} />
          </Fact>
        </Stack>
      )}
      <Fact label={signalText("aiProbability", "ko")}>
        <Probability value={props.card.aiProbability} />
      </Fact>
      <Fact label={signalText("binHitRate", "ko")}>
        {props.card.binHitRate === undefined ? (
          <Text variant="body-sm">{signalText("binHitRateNone", "ko")}</Text>
        ) : (
          <Percent value={props.card.binHitRate} />
        )}
      </Fact>
      <Fact label={signalText("binCount", "ko")}>
        <DataText value={props.card.binCount} variant="body-sm" />
      </Fact>
    </Stack>
  </Disclosure>
);

const SourceRow = (props: { readonly source: SignalSource }): ReactElement => (
  <Inline gap="space-2" align="center" wrap="wrap">
    {props.source.kind === "tool" ? (
      <DataText value={props.source.label} variant="caption" />
    ) : (
      <Badge>{signalText(sourceKeys[props.source.kind], "ko")}</Badge>
    )}
    <DataText value={props.source.label} variant="caption" />
  </Inline>
);

const Sources = (props: {
  readonly sources: readonly SignalSource[];
}): ReactElement => {
  const notice = sourceNotice(props.sources);
  const counted = countedSources(props.sources);
  return (
    <Stack gap="space-1">
      <Text variant="label">{signalText("sources", "ko")}</Text>
      {notice === "none" ? (
        <Text variant="body-sm">{signalText("noSources", "ko")}</Text>
      ) : (
        <Stack gap="space-1">
          {counted.map((source): ReactElement => (
            <SourceRow key={source.id} source={source} />
          ))}
        </Stack>
      )}
      {notice === "external-only" ? (
        <Text variant="body-sm" tone="alert">
          {signalText("externalOnly", "ko")}
        </Text>
      ) : (
        <Stack gap="space-1">{[]}</Stack>
      )}
    </Stack>
  );
};

const ReasonsHeading = (props: {
  readonly card: SignalCardView;
}): ReactElement =>
  (props.card.basis?.kind ?? "probability") === "probability" ? (
    <Text variant="label">{signalText("reasonsTitle", "ko")}</Text>
  ) : (
    <Stack gap="space-1">
      <Text variant="label">{signalText("ruleReasonsTitle", "ko")}</Text>
      <Text variant="caption" tone="ink-muted">
        {signalText("ruleReasonsNotice", "ko")}
      </Text>
    </Stack>
  );

export const Reasons = (props: {
  readonly card: SignalCardView;
}): ReactElement => (
  <Stack gap="space-2">
    <ReasonsHeading card={props.card} />
    <Fact label={signalText("rationale", "ko")}>
      <DataText value={props.card.rationale} variant="body-sm" />
    </Fact>
    <Fact label={signalText("counterargument", "ko")}>
      <DataText value={props.card.counterargument} variant="body-sm" />
    </Fact>
    <Sources sources={props.card.sources} />
  </Stack>
);
