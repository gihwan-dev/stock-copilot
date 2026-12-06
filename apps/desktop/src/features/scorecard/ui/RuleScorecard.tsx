import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { ReactElement } from "react";
import {
  DataText,
  Disclosure,
  EmptyState,
  Inline,
  Percent,
  Skeleton,
  Stack,
  Text,
} from "../../../shared/ds";
import {
  toScreenState,
  type RuleParts,
  type RuleScorecardView,
  type ScreenSources,
} from "../../../shared/ipc";
import {
  queryKeys,
  screenKeys,
  type ChartDecimal,
  type UiText,
} from "../../../shared/lib";
import { detach } from "../../../shared/platform";
import { scorecardText } from "../messages";

type RuleScoreView = RuleParts["score"];
type RuleHorizonView = RuleParts["horizon"];
type RuleResponseView = RuleParts["response"];
type RuleSummaryView = RuleParts["summary"];

const directionText = (direction: RuleScoreView["direction"]): UiText => {
  switch (direction) {
    case "buy":
      return scorecardText("scorecard.ruleBuy", "ko");
    case "sell":
      return scorecardText("scorecard.ruleSell", "ko");
  }
};

const horizonText = (horizon: RuleHorizonView["horizon"]): UiText => {
  switch (horizon) {
    case "5":
      return scorecardText("scorecard.ruleHorizon5", "ko");
    case "20":
      return scorecardText("scorecard.ruleHorizon20", "ko");
    case "60":
      return scorecardText("scorecard.ruleHorizon60", "ko");
  }
};

const groupText = (group: RuleResponseView["group"]): UiText => {
  switch (group) {
    case "executed":
      return scorecardText("scorecard.ruleExecuted", "ko");
    case "skipped":
      return scorecardText("scorecard.ruleSkipped", "ko");
    case "unanswered":
      return scorecardText("scorecard.ruleUnanswered", "ko");
  }
};

const Line = (props: {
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

const Count = (props: {
  readonly label: UiText;
  readonly value: ChartDecimal;
}): ReactElement => (
  <Line label={props.label}>
    <DataText value={props.value} variant="body-sm" />
  </Line>
);

const Summary = (props: {
  readonly result: RuleSummaryView;
  readonly minimum: ChartDecimal;
}): ReactElement => {
  if (props.result.readiness === "too-few")
    return (
      <Count
        label={scorecardText("scorecard.ruleTooFew", "ko")}
        value={props.minimum}
      />
    );
  const { interval } = props.result;
  return (
    <Stack gap="space-1">
      <Line label={scorecardText("scorecard.ruleNet", "ko")}>
        <Percent value={props.result.net} />
      </Line>
      <Line label={scorecardText("scorecard.ruleBenchmark", "ko")}>
        <Percent value={props.result.benchmark} />
      </Line>
      <Line label={scorecardText("scorecard.ruleExcess", "ko")}>
        <Percent value={props.result.excess} />
      </Line>
      <Line label={scorecardText("scorecard.ruleMae", "ko")}>
        <Percent value={props.result.mae} />
      </Line>
      {interval === undefined ? (
        <Text variant="body-sm" tone="ink-muted">
          {scorecardText("scorecard.ruleIntervalWaiting", "ko")}
        </Text>
      ) : (
        <Line label={scorecardText("scorecard.ruleInterval", "ko")}>
          <Inline gap="space-1" align="center">
            <Percent value={interval.low} />
            <Text variant="body-sm">
              {scorecardText("scorecard.intervalTo", "ko")}
            </Text>
            <Percent value={interval.high} />
          </Inline>
        </Line>
      )}
      <Text variant="caption" tone="ink-muted">
        {scorecardText("scorecard.ruleEstimate", "ko")}
      </Text>
    </Stack>
  );
};

const Horizon = (props: {
  readonly horizon: RuleHorizonView;
  readonly minimum: ChartDecimal;
}): ReactElement => (
  <Stack gap="space-2">
    <Text variant="label">{horizonText(props.horizon.horizon)}</Text>
    <Count
      label={scorecardText("scorecard.ruleResolved", "ko")}
      value={props.horizon.resolved}
    />
    <Count
      label={scorecardText("scorecard.rulePending", "ko")}
      value={props.horizon.pending}
    />
    <Count
      label={scorecardText("scorecard.ruleUnavailable", "ko")}
      value={props.horizon.unavailable}
    />
    <Summary result={props.horizon.summary} minimum={props.minimum} />
    <Disclosure title={scorecardText("scorecard.ruleByResponse", "ko")}>
      <Stack gap="space-3">
        {props.horizon.responses.map((response): ReactElement => (
          <Stack key={response.id} gap="space-1">
            <Text variant="body-sm">{groupText(response.group)}</Text>
            <Count
              label={scorecardText("scorecard.ruleResolved", "ko")}
              value={response.resolved}
            />
            <Summary result={response.summary} minimum={props.minimum} />
          </Stack>
        ))}
      </Stack>
    </Disclosure>
  </Stack>
);

const Ready = (props: { readonly view: RuleScorecardView }): ReactElement => (
  <Stack gap="space-6">
    {props.view.version === "older-excluded" ? (
      <Count
        label={scorecardText("scorecard.ruleOlder", "ko")}
        value={props.view.older}
      />
    ) : (
      <Stack gap="space-1">{[]}</Stack>
    )}
    {props.view.rules.map((rule): ReactElement => (
      <Stack key={rule.id} gap="space-4">
        <Inline gap="space-2" align="center" wrap="wrap">
          <Text variant="label">{directionText(rule.direction)}</Text>
        </Inline>
        <Count
          label={scorecardText("scorecard.ruleSignals", "ko")}
          value={rule.signals}
        />
        {rule.horizons.map((horizon): ReactElement => (
          <Horizon
            key={horizon.id}
            horizon={horizon}
            minimum={props.view.minimum}
          />
        ))}
      </Stack>
    ))}
  </Stack>
);

export const RuleScorecard = (props: {
  readonly load: ScreenSources["ruleScorecard"];
}): ReactElement => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.ruleScorecard,
    queryFn: props.load,
  });
  const view = toScreenState(query.data, (data) =>
    data.status === "empty" ? "empty" : "filled",
  );
  switch (view.status) {
    case "loading":
      return <Skeleton variant="text" lines={3} />;
    case "empty":
      return <EmptyState title={scorecardText("scorecard.ruleEmpty", "ko")} />;
    case "error":
      return (
        <EmptyState
          title={scorecardText("scorecard.ruleError", "ko")}
          action={{
            label: scorecardText("scorecard.retry", "ko"),
            onPress: (): void => {
              detach({
                kind: "invalidate-queries",
                client,
                keys: [queryKeys.ruleScorecard],
              });
            },
          }}
        />
      );
    case "ready":
      return <Ready view={view.data} />;
  }
};
