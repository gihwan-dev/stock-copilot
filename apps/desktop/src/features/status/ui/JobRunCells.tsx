import type { ReactElement } from "react";
import { Badge, Button, Text } from "../../../shared/ds";
import type { DataJobStatus } from "../../../shared/ipc";
import { statusText } from "../messages";
import { runAvailability, type JobRowState } from "../model/job-rows";

const lastRun = (row: DataJobStatus): ReactElement => {
  if (row.lastRun === undefined)
    return <Text variant="body-sm">{statusText("dataNever", "ko")}</Text>;
  const label = statusText(`run.${row.lastRun.outcome}`, "ko");
  return row.lastRun.outcome === "failed" ? (
    <Badge tone="alert">{label}</Badge>
  ) : (
    <Text variant="body-sm">{label}</Text>
  );
};

export const RunState = (props: {
  readonly row: DataJobStatus;
  readonly state: JobRowState;
}): ReactElement => {
  switch (props.state.activity) {
    case "idle":
      return lastRun(props.row);
    case "running":
      return (
        <Badge tone="primary">{statusText("activity.running", "ko")}</Badge>
      );
    case "queued":
    case "requesting":
      return (
        <Badge>{statusText(`activity.${props.state.activity}`, "ko")}</Badge>
      );
    case "request-failed":
      return (
        <Badge tone="alert">
          {statusText("activity.request-failed", "ko")}
        </Badge>
      );
  }
};

export const RunAction = (props: {
  readonly state: JobRowState;
  readonly onRun: () => void;
}): ReactElement | null =>
  props.state.manualRun === "available" ? (
    <Button
      variant="secondary"
      size="control-height-sm"
      disabled={runAvailability(props.state)}
      onClick={props.onRun}
    >
      {statusText("runNow", "ko")}
    </Button>
  ) : null;
