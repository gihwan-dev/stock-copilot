import { useMutation } from "@tanstack/react-query";
import type { ReactElement } from "react";
import { Button, Divider, Inline, Stack } from "../../../shared/ds";
import type { ScreenSources } from "../../../shared/ipc";
import { scorecardText } from "../messages";
import {
  feedbackOf,
  RuleExportStatus,
  type RuleExportFeedback,
} from "./RuleExportStatus";

export const RuleExportAction = (props: {
  readonly exportSignals: ScreenSources["exportRuleSignals"];
}): ReactElement => {
  const mutation = useMutation({
    mutationFn: props.exportSignals,
  });
  const feedback: RuleExportFeedback = feedbackOf(
    mutation.isPending ? "pending" : "idle",
    mutation.data,
  );
  return (
    <Stack gap="space-2">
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
      <Divider />
    </Stack>
  );
};
