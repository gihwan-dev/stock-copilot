import type { ReactElement } from "react";
import {
  DataText,
  Inline,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type {
  IpcFailure,
  RuleSignalExportSummaryView,
} from "../../../shared/ipc";
import type { ChartDecimal, Result, UiText } from "../../../shared/lib";
import { scorecardText } from "../messages";

export type RuleExportFeedback =
  | { readonly status: "idle" }
  | { readonly status: "pending" }
  | { readonly status: "done"; readonly summary: RuleSignalExportSummaryView }
  | { readonly status: "failed" };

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

export const feedbackOf = (
  pending: "pending" | "idle",
  reply: Result<RuleSignalExportSummaryView, IpcFailure> | undefined,
): RuleExportFeedback => {
  if (pending === "pending") return { status: "pending" };
  if (reply === undefined) return { status: "idle" };
  if (reply.kind === "ok") return { status: "done", summary: reply.value };
  return { status: "failed" };
};

export const RuleExportStatus = (props: {
  readonly feedback: RuleExportFeedback;
}): ReactElement => {
  switch (props.feedback.status) {
    case "idle":
      return (
        <Text variant="caption" tone="ink-muted" live="polite">
          {scorecardText("scorecard.ruleExportHint", "ko")}
        </Text>
      );
    case "pending":
      return (
        <Text variant="caption" tone="ink-muted" live="polite">
          {scorecardText("scorecard.ruleExporting", "ko")}
        </Text>
      );
    case "failed":
      return (
        <Text variant="caption" tone="alert" live="polite">
          {scorecardText("scorecard.ruleExportFailed", "ko")}
        </Text>
      );
    case "done":
      return (
        <Stack gap="space-1">
          <Text variant="caption" tone="ink-muted" live="polite">
            {scorecardText("scorecard.ruleExportDone", "ko")}
          </Text>
          <Line label={scorecardText("scorecard.ruleExportAt", "ko")}>
            <TimestampText
              value={props.feedback.summary.exportedAt}
              freshness="record"
            />
          </Line>
          <Count
            label={scorecardText("scorecard.ruleExportCount", "ko")}
            value={props.feedback.summary.exportedCount}
          />
          <Line label={scorecardText("scorecard.ruleExportPath", "ko")}>
            <DataText value={props.feedback.summary.savedPath} variant="code" />
          </Line>
        </Stack>
      );
  }
};
