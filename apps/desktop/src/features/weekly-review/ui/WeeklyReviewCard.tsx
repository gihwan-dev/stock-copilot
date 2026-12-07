import type { ReactElement } from "react";
import {
  Badge,
  Card,
  DataText,
  EmptyState,
  Inline,
  Skeleton,
  Stack,
  Text,
} from "../../../shared/ds";
import type {
  ScreenSources,
  WeeklyFindingKind,
  WeeklyFindingView,
  WeeklyNarrativeStatus,
  WeeklyReviewCardView,
  WeeklySecurityType,
} from "../../../shared/ipc";
import { weeklyReviewText, type WeeklyReviewMessageKey } from "../messages";
import { useWeeklyReview } from "../model/weekly-review";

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
} as const satisfies Readonly<Record<WeeklyFindingKind, WeeklyReviewMessageKey>>;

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

const missingNarrativeKeys = {
  interrupted: "weeklyReview.narrativeInterrupted",
  unavailable: "weeklyReview.narrativeUnavailable",
  rejected: "weeklyReview.narrativeRejected",
} as const satisfies Readonly<
  Record<Exclude<WeeklyNarrativeStatus, "written">, WeeklyReviewMessageKey>
>;

type BadgeTone = "neutral" | "primary" | "alert";

const reviewStatusBadge = (
  card: WeeklyReviewCardView,
): { readonly tone: BadgeTone; readonly key: WeeklyReviewMessageKey } => {
  if (card.findingsStatus === "unavailable") {
    return { tone: "neutral", key: "weeklyReview.unavailableBadge" };
  }
  if (card.findings.length === 0) {
    return { tone: "primary", key: "weeklyReview.clearBadge" };
  }
  return { tone: "alert", key: "weeklyReview.attentionBadge" };
};

const FindingLine = (props: {
  readonly item: WeeklyFindingView;
}): ReactElement => (
  <Inline gap="space-2" align="center" wrap="wrap">
    <Text variant="body-sm">
      {weeklyReviewText(findingKeys[props.item.kind], "ko")}
    </Text>
    {props.item.target === null ? (
      []
    ) : (
      <DataText value={props.item.target} variant="emphasis" />
    )}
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
        <DataText value={props.item.count} variant="emphasis" />
        <Text variant="body-sm">
          {weeklyReviewText("weeklyReview.countUnit", "ko")}
        </Text>
      </Inline>
    )}
  </Inline>
);

const SummaryBadges = (props: {
  readonly card: WeeklyReviewCardView;
}): ReactElement => {
  const status = reviewStatusBadge(props.card);
  const scorecardKey: WeeklyReviewMessageKey =
    props.card.scorecard === "refreshed"
      ? "weeklyReview.scorecardRefreshed"
      : "weeklyReview.scorecardFailed";
  return (
    <Inline gap="space-2" align="center" wrap="wrap">
      <Badge tone={status.tone}>{weeklyReviewText(status.key, "ko")}</Badge>
      <Badge tone={props.card.scorecard === "refreshed" ? "neutral" : "alert"}>
        {weeklyReviewText(scorecardKey, "ko")}
      </Badge>
    </Inline>
  );
};

const NarrativeBlock = (props: {
  readonly card: WeeklyReviewCardView;
}): ReactElement => {
  if (
    props.card.narrativeStatus === "written" &&
    props.card.narrative !== null
  ) {
    return <DataText value={props.card.narrative} variant="body-sm" />;
  }
  const key =
    props.card.narrativeStatus === "written"
      ? "weeklyReview.narrativeUnavailable"
      : missingNarrativeKeys[props.card.narrativeStatus];
  return (
    <Text variant="body-sm" tone="ink-muted">
      {weeklyReviewText(key, "ko")}
    </Text>
  );
};

const ReadyBody = (props: {
  readonly card: WeeklyReviewCardView;
}): ReactElement => (
  <Stack gap="space-3">
    <SummaryBadges card={props.card} />
    {props.card.findings.length === 0 ? (
      <Text variant="body-sm">
        {weeklyReviewText("weeklyReview.clearBody", "ko")}
      </Text>
    ) : (
      <Stack gap="space-2">
        {props.card.findings.map(
          (item): ReactElement => (
            <FindingLine key={item.id} item={item} />
          ),
        )}
      </Stack>
    )}
    <NarrativeBlock card={props.card} />
  </Stack>
);

const EmptyCard = (): ReactElement => (
  <Card title={weeklyReviewText("weeklyReview.title", "ko")}>
    <EmptyState title={weeklyReviewText("weeklyReview.emptyTitle", "ko")}>
      {weeklyReviewText("weeklyReview.emptyBody", "ko")}
    </EmptyState>
  </Card>
);

const ReadyWeeklyReviewCard = (props: {
  readonly card: WeeklyReviewCardView;
}): ReactElement => (
  <Card
    title={weeklyReviewText("weeklyReview.title", "ko")}
    meta={
      <Inline gap="space-1" align="center">
        <Text variant="caption">
          {weeklyReviewText("weeklyReview.weekLabel", "ko")}
        </Text>
        <DataText value={props.card.week} variant="caption" />
      </Inline>
    }
  >
    <ReadyBody card={props.card} />
  </Card>
);

export const WeeklyReviewCard = (props: {
  readonly load: ScreenSources["weeklyReview"];
}): ReactElement => {
  const review = useWeeklyReview(props.load);
  const view = review.view;
  const title = weeklyReviewText("weeklyReview.title", "ko");
  switch (view.status) {
    case "loading":
      return (
        <Card title={title}>
          <Skeleton variant="text" lines={3} />
        </Card>
      );
    case "empty":
      return <EmptyCard />;
    case "error":
      return (
        <Card title={title}>
          <EmptyState
            title={weeklyReviewText("weeklyReview.errorTitle", "ko")}
            action={{
              label: weeklyReviewText("weeklyReview.retry", "ko"),
              onPress: review.retry,
            }}
          />
        </Card>
      );
    case "ready":
      return view.data.status === "empty" ? (
        <EmptyCard />
      ) : (
        <ReadyWeeklyReviewCard card={view.data.card} />
      );
  }
};
