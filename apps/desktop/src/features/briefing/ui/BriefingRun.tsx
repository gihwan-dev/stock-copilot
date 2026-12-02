import type { ReactElement } from "react";
import { Button, Inline, Text } from "../../../shared/ds";
import { manualRunAction, type ManualRunPhase } from "../../../shared/ipc";
import { briefingText, type BriefingMessageKey } from "../messages";
import type { BriefingRun } from "../model/runs";

const notes = {
  idle: undefined,
  queued: undefined,
  running: undefined,
  requesting: undefined,
  "waiting-busy": "run.waiting-busy",
  "waiting-limit": "run.waiting-limit",
  "waiting-unavailable": "run.waiting-unavailable",
  "request-failed": "run.request-failed",
} as const satisfies Readonly<
  Record<ManualRunPhase, BriefingMessageKey | undefined>
>;

export const RunNote = (props: {
  readonly phase: ManualRunPhase;
}): ReactElement | null => {
  const note = notes[props.phase];
  if (note === undefined) return null;
  return (
    <Text
      variant="caption"
      tone={props.phase === "request-failed" ? "alert" : "ink-muted"}
    >
      {briefingText(note, "ko")}
    </Text>
  );
};

export const RunButton = (props: {
  readonly run: BriefingRun;
}): ReactElement => {
  const action = manualRunAction(props.run.state.phase);
  return action === "cancel" ? (
    <Button
      variant="secondary"
      size="control-height-sm"
      onClick={props.run.onCancel}
    >
      {briefingText("cancelRun", "ko")}
    </Button>
  ) : (
    <Button
      variant="secondary"
      size="control-height-sm"
      disabled={action === "busy" ? "disabled" : "enabled"}
      onClick={props.run.onRun}
    >
      {briefingText("runNow", "ko")}
    </Button>
  );
};

export const runVisibility = (
  run: BriefingRun | undefined,
): "shown" | "hidden" =>
  run?.state.manualRun === "available" ? "shown" : "hidden";

export const RunControl = (props: {
  readonly run: BriefingRun | undefined;
}): ReactElement | null => {
  const run = props.run;
  if (run?.state.manualRun !== "available") return null;
  return (
    <Inline gap="space-2" align="center" wrap="wrap">
      {[
        ...(notes[run.state.phase] === undefined
          ? []
          : [<RunNote key="note" phase={run.state.phase} />]),
        <RunButton key="button" run={run} />,
      ]}
    </Inline>
  );
};
