import type { ReactElement } from "react";
import {
  Badge,
  Button,
  Card,
  DataText,
  EmptyState,
  Inline,
  Skeleton,
  ReservedNotice,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type { ScreenSources, ThesisView } from "../../../shared/ipc";
import { emptyFreeText, type EntityId } from "../../../shared/lib";
import { instrumentsText } from "../messages";
import { useThesis } from "../model/instruments";

const DecisionActions = (props: {
  readonly sequence: EntityId | undefined;
  readonly decision: ReturnType<typeof useThesis>;
}): ReactElement => (
  <Inline gap="space-1">
    {props.sequence === undefined
      ? []
      : (["confirm", "reject"] as const).map((action) => (
          <Button
            key={action}
            size="control-height-sm"
            disabled={
              props.decision.decisionState === "saving" ? "disabled" : "enabled"
            }
            onClick={(): void => {
              if (props.sequence !== undefined)
                props.decision.decide(props.sequence, action);
            }}
          >
            {instrumentsText(
              action === "confirm" ? "confirmClaim" : "rejectClaim",
              "ko",
            )}
          </Button>
        ))}
  </Inline>
);

const ThesisReady = (props: {
  readonly view: ThesisView;
  readonly decision: ReturnType<typeof useThesis>;
}): ReactElement => (
  <Stack gap="space-3">
    <Text variant="label">{instrumentsText("thesisCurrent", "ko")}</Text>
    <Stack gap="space-2">
      {props.view.claims.map((claim): ReactElement => (
        <Inline key={claim.id} gap="space-2" align="center" wrap="wrap">
          <Badge tone={claim.status === "confirmed" ? "neutral" : "alert"}>
            {instrumentsText(
              claim.status === "confirmed" ? "confirmed" : "needsReview",
              "ko",
            )}
          </Badge>
          {claim.text === emptyFreeText ? (
            <Text variant="body-sm">
              {instrumentsText("criterionFallback", "ko")}
            </Text>
          ) : (
            <DataText value={claim.text} variant="body-sm" />
          )}
          <DecisionActions
            decision={props.decision}
            sequence={claim.pendingSequence}
          />
        </Inline>
      ))}
    </Stack>
    <ReservedNotice
      tone="alert"
      message={
        props.decision.decisionState === "failed"
          ? instrumentsText("decisionError", "ko")
          : undefined
      }
    />
    <Text variant="label">{instrumentsText("thesisHistory", "ko")}</Text>
    <Stack gap="space-2">
      {props.view.history.map((revision): ReactElement => (
        <Inline key={revision.id} gap="space-2" align="center" wrap="wrap">
          {revision.at === undefined ? (
            <Text variant="caption" tone="ink-muted">
              {instrumentsText("thesisTimeUnknown", "ko")}
            </Text>
          ) : (
            <TimestampText
              value={revision.at}
              variant="caption"
              freshness="record"
            />
          )}
          <DataText value={revision.summary} variant="body-sm" />
        </Inline>
      ))}
    </Stack>
  </Stack>
);

const ThesisBody = (props: {
  readonly load: ScreenSources["thesis"];
  readonly instrument: EntityId;
}): ReactElement => {
  const thesis = useThesis(props.load, props.instrument);
  switch (thesis.view.status) {
    case "loading":
      return (
        <Stack gap="space-2">
          <Text variant="caption">
            {instrumentsText("thesisLoading", "ko")}
          </Text>
          <Skeleton variant="text" lines={3} />
        </Stack>
      );
    case "empty":
      return (
        <Text variant="body-sm" tone="ink-muted">
          {instrumentsText("thesisEmpty", "ko")}
        </Text>
      );
    case "error":
      return (
        <EmptyState
          title={instrumentsText("thesisError", "ko")}
          action={{
            label: instrumentsText("retry", "ko"),
            onPress: thesis.retry,
          }}
        />
      );
    case "ready":
      return <ThesisReady view={thesis.view.data} decision={thesis} />;
  }
};

export const ThesisNotes = (props: {
  readonly load: ScreenSources["thesis"];
  readonly instrument: EntityId;
}): ReactElement => (
  <Card title={instrumentsText("thesisTitle", "ko")}>
    <ThesisBody
      key={props.instrument}
      load={props.load}
      instrument={props.instrument}
    />
  </Card>
);
