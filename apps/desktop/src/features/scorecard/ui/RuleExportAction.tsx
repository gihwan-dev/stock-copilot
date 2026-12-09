import { useMutation } from "@tanstack/react-query";
import type { ReactElement } from "react";
import { Button, Divider, Inline, Stack } from "../../../shared/ds";
import type { ScreenSources } from "../../../shared/ipc";
import { scorecardText } from "../messages";
import {
  feedbackOf,
  RuleExportStatus,
  type RuleExportFeedback,
  type RuleExportPhase,
} from "./RuleExportStatus";

const exportPhase = (
  pending: "pending" | "idle",
  errored: "failed" | "ok",
): RuleExportPhase => {
  if (pending === "pending") return "pending";
  if (errored === "failed") return "failed";
  return "idle";
};

export const RuleExportAction = (props: {
  readonly exportSignals: ScreenSources["exportRuleSignals"];
}): ReactElement => {
  const mutation = useMutation({
    mutationFn: props.exportSignals,
  });
  const feedback: RuleExportFeedback = feedbackOf(
    exportPhase(
      mutation.isPending ? "pending" : "idle",
      mutation.isError ? "failed" : "ok",
    ),
    mutation.data,
  );
  return (
    <Stack gap="space-2">
      <Divider />
      <Inline gap="space-2" align="center" wrap="wrap">
        <Button
          variant="secondary"
          size="control-height-sm"
          disabled={mutation.isPending ? "disabled" : "enabled"}
          onClick={(): void => {
            mutation.mutate();
          }}
        >
          {scorecardText("scorecard.ruleExport", "ko")}
        </Button>
      </Inline>
      <RuleExportStatus feedback={feedback} />
    </Stack>
  );
};
