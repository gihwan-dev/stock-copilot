import type { ReactElement } from "react";
import { Badge, Button, Text } from "../../../shared/ds";
import type { DataJobStatus } from "../../../shared/ipc";
import { statusText } from "../messages";
import {
  rowAction,
  runAvailability,
  type JobRowState,
} from "../model/job-rows";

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
  const activity = props.state.activity;
  if (activity === "idle") return lastRun(props.row);
  if (activity === "running")
    return <Badge tone="primary">{statusText("activity.running", "ko")}</Badge>;
  if (activity === "request-failed")
    return (
      <Badge tone="alert">{statusText("activity.request-failed", "ko")}</Badge>
    );
  return <Badge>{statusText(`activity.${activity}`, "ko")}</Badge>;
};

export const RunAction = (props: {
  readonly state: JobRowState;
  readonly onRun: () => void;
  readonly onCancel: () => void;
}): ReactElement | null => {
  if (props.state.manualRun === "unavailable") return null;
  return rowAction(props.state) === "cancel" ? (
    <Button
      variant="secondary"
      size="control-height-sm"
      onClick={props.onCancel}
    >
      {statusText("cancelRun", "ko")}
    </Button>
  ) : (
    <Button
      variant="secondary"
      size="control-height-sm"
      disabled={runAvailability(props.state)}
      onClick={props.onRun}
    >
      {statusText("runNow", "ko")}
    </Button>
  );
};
