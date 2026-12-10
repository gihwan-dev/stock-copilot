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
  TimestampText,
} from "../../../shared/ds";
import type {
  ScreenSources,
  WeeklyNarrativeStatus,
  WeeklyReviewCardView,
} from "../../../shared/ipc";
import { weeklyReviewText, type WeeklyReviewMessageKey } from "../messages";
import {
  useWeeklyReview,
  type WeeklyReviewRefetchPhase,
} from "../model/weekly-review";
import { FindingLine, type OpenInstrument } from "./FindingLine";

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
  readonly onOpenInstrument?: OpenInstrument;
}): ReactElement => (
  <Stack gap="space-3">
    <SummaryBadges card={props.card} />
    {props.card.findings.length === 0 ? (
      <Text variant="body-sm">
        {weeklyReviewText("weeklyReview.clearBody", "ko")}
      </Text>
    ) : (
      <Stack gap="space-2">
        {props.card.findings.map((item): ReactElement => (
          <FindingLine
            key={item.id}
            item={item}
            onOpenInstrument={props.onOpenInstrument}
          />
        ))}
      </Stack>
    )}
    <NarrativeBlock card={props.card} />
  </Stack>
);

const EmptyCard = (props: {
  readonly refetchPhase: WeeklyReviewRefetchPhase;
  readonly task: "running" | "idle";
}): ReactElement => (
  <Card
    title={weeklyReviewText("weeklyReview.title", "ko")}
    meta={
      props.task === "running" ? (
        <Badge tone="primary">
          {weeklyReviewText("weeklyReview.running", "ko")}
        </Badge>
      ) : undefined
    }
    activity={{
      phase: props.refetchPhase,
      label: weeklyReviewText("weeklyReview.refreshing", "ko"),
    }}
  >
    <Stack gap="space-1">
      <Text variant="body-sm" tone="ink-muted">
        {weeklyReviewText("weeklyReview.emptyTitle", "ko")}
      </Text>
      <Text variant="caption" tone="ink-muted">
        {weeklyReviewText("weeklyReview.emptyBody", "ko")}
      </Text>
    </Stack>
  </Card>
);

const ReadyWeeklyReviewCard = (props: {
  readonly card: WeeklyReviewCardView;
  readonly refetchPhase: WeeklyReviewRefetchPhase;
  readonly onOpenInstrument?: OpenInstrument;
}): ReactElement => (
  <Card
    title={weeklyReviewText("weeklyReview.title", "ko")}
    activity={{
      phase: props.refetchPhase,
      label: weeklyReviewText("weeklyReview.refreshing", "ko"),
    }}
    meta={
      <Inline gap="space-2" align="center" wrap="wrap">
        <Inline gap="space-1" align="center">
          <Text variant="caption">
            {weeklyReviewText("weeklyReview.weekLabel", "ko")}
          </Text>
          <DataText value={props.card.week} variant="caption" />
        </Inline>
        {props.card.checkedAt === undefined ? (
          []
        ) : (
          <TimestampText value={props.card.checkedAt} freshness="record" />
        )}
      </Inline>
    }
  >
    <ReadyBody card={props.card} onOpenInstrument={props.onOpenInstrument} />
  </Card>
);

export const WeeklyReviewCard = (props: {
  readonly load: ScreenSources["weeklyReview"];
  readonly onOpenInstrument?: OpenInstrument;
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
      return <EmptyCard refetchPhase={review.phase} task={review.task} />;
    case "error":
      return (
        <Card
          title={title}
          activity={{
            phase: review.phase,
            label: weeklyReviewText("weeklyReview.refreshing", "ko"),
          }}
        >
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
        <EmptyCard refetchPhase={review.phase} task={review.task} />
      ) : (
        <ReadyWeeklyReviewCard
          card={view.data.card}
          refetchPhase={review.phase}
          onOpenInstrument={props.onOpenInstrument}
        />
      );
  }
};
