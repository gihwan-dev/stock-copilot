import type { ReactElement } from "react";
import { Badge, DataText, Inline, Text } from "../../../shared/ds";
import type {
  WeeklyFindingKind,
  WeeklyFindingView,
  WeeklySecurityType,
} from "../../../shared/ipc";
import type { EntityId } from "../../../shared/lib";
import { weeklyReviewText, type WeeklyReviewMessageKey } from "../messages";

export type OpenInstrument = ((symbol: EntityId) => void) | undefined;

const findingKeys = {
  "instrument-cap": "weeklyReview.finding.instrument-cap",
  "instrument-warning": "weeklyReview.finding.instrument-warning",
  "sector-cap": "weeklyReview.finding.sector-cap",
  "excluded-sector": "weeklyReview.finding.excluded-sector",
  "excluded-type": "weeklyReview.finding.excluded-type",
  "excluded-non-common-share": "weeklyReview.finding.excluded-non-common-share",
  "sector-unassigned-holdings":
    "weeklyReview.finding.sector-unassigned-holdings",
  "minimum-cash": "weeklyReview.finding.minimum-cash",
  "concentration-warning": "weeklyReview.finding.concentration-warning",
  "concentration-unavailable": "weeklyReview.finding.concentration-unavailable",
  "unresolved-principles": "weeklyReview.finding.unresolved-principles",
  "valuation-unavailable": "weeklyReview.finding.valuation-unavailable",
} as const satisfies Readonly<
  Record<WeeklyFindingKind, WeeklyReviewMessageKey>
>;

const securityTypeKeys = {
  stock: "weeklyReview.securityType.stock",
  "foreign-stock": "weeklyReview.securityType.foreign-stock",
  "depositary-receipt": "weeklyReview.securityType.depositary-receipt",
  "infrastructure-fund": "weeklyReview.securityType.infrastructure-fund",
  reit: "weeklyReview.securityType.reit",
  etf: "weeklyReview.securityType.etf",
  "foreign-etf": "weeklyReview.securityType.foreign-etf",
  etn: "weeklyReview.securityType.etn",
  "stock-warrants": "weeklyReview.securityType.stock-warrants",
} as const satisfies Readonly<
  Record<WeeklySecurityType, WeeklyReviewMessageKey>
>;

const FindingTarget = (props: {
  readonly target: WeeklyFindingView["target"];
  readonly symbol: WeeklyFindingView["symbol"];
  readonly onOpenInstrument: OpenInstrument;
}): ReactElement | readonly [] => {
  if (props.target === null) return [];
  const symbol = props.symbol;
  const open = props.onOpenInstrument;
  if (symbol !== null && open !== undefined) {
    return (
      <DataText
        value={props.target}
        variant="body-sm"
        onPress={(): void => {
          open(symbol);
        }}
      />
    );
  }
  return <DataText value={props.target} variant="body-sm" />;
};

export const FindingLine = (props: {
  readonly item: WeeklyFindingView;
  readonly onOpenInstrument?: OpenInstrument;
}): ReactElement => (
  <Inline gap="space-2" align="center" wrap="wrap">
    <Text variant="body-sm">
      {weeklyReviewText(findingKeys[props.item.kind], "ko")}
    </Text>
    <FindingTarget
      target={props.item.target}
      symbol={props.item.symbol}
      onOpenInstrument={props.onOpenInstrument}
    />
    {props.item.securityType === null ? (
      []
    ) : (
      <Badge tone="neutral">
        {weeklyReviewText(securityTypeKeys[props.item.securityType], "ko")}
      </Badge>
    )}
    {props.item.count === null ? (
      []
    ) : (
      <Inline gap="space-1" align="center">
        <DataText value={props.item.count} variant="body-sm" />
        <Text variant="body-sm">
          {weeklyReviewText("weeklyReview.countUnit", "ko")}
        </Text>
      </Inline>
    )}
  </Inline>
);
