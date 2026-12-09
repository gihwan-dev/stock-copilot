import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type ReactElement } from "react";
import {
  DataText,
  Disclosure,
  EmptyState,
  Inline,
  SegmentedControl,
  Skeleton,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import {
  toScreenState,
  type ScorecardScreenView,
  type ScreenSources,
} from "../../../shared/ipc";
import {
  emptyInputValue,
  parseInputValue,
  queryKeys,
  screenKeys,
  type InputValue,
} from "../../../shared/lib";
import { detach } from "../../../shared/platform";
import { scorecardText } from "../messages";
import { CombinationView } from "./CombinationView";
import { RuleScorecard } from "./RuleScorecard";

type ScorecardKind = "estimate" | "rule";

const kindValue = (kind: ScorecardKind): InputValue => {
  const parsed = parseInputValue(kind);
  return parsed.kind === "ok" ? parsed.value : emptyInputValue;
};

const kinds = [
  {
    value: kindValue("estimate"),
    label: scorecardText("scorecard.kindEstimate", "ko"),
  },
  {
    value: kindValue("rule"),
    label: scorecardText("scorecard.kindRule", "ko"),
  },
] as const;

const Ready = (props: { readonly view: ScorecardScreenView }): ReactElement => (
  <Stack gap="space-6">
    {props.view.asOf === undefined ? (
      []
    ) : (
      <Inline gap="space-1" align="center">
        <Text variant="caption" tone="ink-muted">
          {scorecardText("scorecard.asOf", "ko")}
        </Text>
        <TimestampText value={props.view.asOf} freshness="record" />
      </Inline>
    )}
    {props.view.combinations.map((combination): ReactElement => (
      <Stack key={combination.id} gap="space-3">
        <Inline gap="space-2" align="center" wrap="wrap">
          <Text variant="label">
            {scorecardText("scorecard.combination", "ko")}
          </Text>
          <DataText value={combination.model} />
          <DataText value={combination.horizon} />
        </Inline>
        <CombinationView combination={combination} />
      </Stack>
    ))}
  </Stack>
);

const Body = (props: {
  readonly load: ScreenSources["scorecard"];
}): ReactElement => {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: screenKeys.scorecard,
    queryFn: props.load,
  });
  const view = toScreenState(query.data, (data) =>
    data.combinations.length === 0 ? "empty" : "filled",
  );
  switch (view.status) {
    case "loading":
      return <Skeleton variant="text" lines={3} />;
    case "empty":
      return <EmptyState title={scorecardText("scorecard.empty", "ko")} />;
    case "error":
      return (
        <EmptyState
          title={scorecardText("scorecard.error", "ko")}
          action={{
            label: scorecardText("scorecard.retry", "ko"),
            onPress: (): void => {
              detach({
                kind: "invalidate-queries",
                client,
                keys: [queryKeys.scorecard],
              });
            },
          }}
        />
      );
    case "ready":
      return <Ready view={view.data} />;
  }
};

export const ScorecardPanel = (props: {
  readonly load: ScreenSources["scorecard"];
  readonly ruleLoad: ScreenSources["ruleScorecard"];
  readonly ruleExport: ScreenSources["exportRuleSignals"];
}): ReactElement => {
  const [kind, setKind] = useState<InputValue>(() => kindValue("estimate"));
  return (
    <Disclosure title={scorecardText("scorecard.title", "ko")}>
      <Stack gap="space-4">
        <SegmentedControl
          label={scorecardText("scorecard.kind", "ko")}
          options={kinds}
          value={kind}
          onChange={setKind}
        />
        {kind === kindValue("rule") ? (
          <RuleScorecard
            load={props.ruleLoad}
            exportSignals={props.ruleExport}
          />
        ) : (
          <Body load={props.load} />
        )}
      </Stack>
    </Disclosure>
  );
};
