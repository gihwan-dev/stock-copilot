import type { ReactElement } from "react";
import {
  Badge,
  Button,
  Card,
  Skeleton,
  Stack,
  Table,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type {
  DataJobStatus,
  DataStatusView,
  IpcFailure,
  JobRunClient,
} from "../../../shared/ipc";
import type { Result, Timestamp } from "../../../shared/lib";
import { statusText } from "../messages";
import { useDataStatus } from "../model/data-status";
import {
  runAvailability,
  useJobRuns,
  type JobRowState,
  type JobRunControl,
} from "../model/job-activity";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

const When = (props: {
  readonly at: Timestamp | undefined;
  readonly missing: "dataNever" | "dataNoSchedule";
}): ReactElement =>
  props.at === undefined ? (
    <Text variant="body-sm" tone="ink-muted">
      {statusText(props.missing, "ko")}
    </Text>
  ) : (
    <TimestampText value={props.at} variant="body-sm" />
  );

export const LastRun = (props: {
  readonly row: DataJobStatus;
}): ReactElement => {
  if (props.row.lastRun === undefined)
    return <Text variant="body-sm">{statusText("dataNever", "ko")}</Text>;
  const label = statusText(`run.${props.row.lastRun.outcome}`, "ko");
  return props.row.lastRun.outcome === "failed" ? (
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
      return <LastRun row={props.row} />;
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

const JobRow = (props: {
  readonly row: DataJobStatus;
  readonly state: JobRowState;
  readonly onRun: () => void;
}): ReactElement => (
  <TableRow>
    <TableRowHeader>{statusText(`job.${props.row.job}`, "ko")}</TableRowHeader>
    <TableCell>
      <When at={props.row.lastSuccess} missing="dataNever" />
    </TableCell>
    <TableCell>
      <When at={props.row.nextRun} missing="dataNoSchedule" />
    </TableCell>
    <TableCell>
      <RunState row={props.row} state={props.state} />
    </TableCell>
    <TableCell>
      <RunAction state={props.state} onRun={props.onRun} />
    </TableCell>
  </TableRow>
);

const JobTable = (props: {
  readonly view: DataStatusView;
  readonly runs: JobRunControl;
}): ReactElement =>
  props.view.jobs.length === 0 ? (
    <TableRoot empty={statusText("dataEmpty", "ko")} />
  ) : (
    <TableRoot dense="dense">
      <TableHead>
        <TableRow>
          <TableHeader>{statusText("dataJob", "ko")}</TableHeader>
          <TableHeader>{statusText("dataLastSuccess", "ko")}</TableHeader>
          <TableHeader>{statusText("dataNextRun", "ko")}</TableHeader>
          <TableHeader>{statusText("dataLastRun", "ko")}</TableHeader>
          <TableHeader>{statusText("dataRunColumn", "ko")}</TableHeader>
        </TableRow>
      </TableHead>
      <TableBody>
        {props.view.jobs.map((row): ReactElement => (
          <JobRow
            key={row.job}
            row={row}
            state={props.runs.stateOf(row.job)}
            onRun={(): void => {
              props.runs.run(row.job);
            }}
          />
        ))}
      </TableBody>
    </TableRoot>
  );

const Body = (props: {
  readonly load: () => Promise<Result<DataStatusView, IpcFailure>>;
  readonly jobs: JobRunClient;
}): ReactElement => {
  const state = useDataStatus(props.load);
  const runs = useJobRuns(props.jobs);
  switch (state.status) {
    case "loading":
      return <Skeleton variant="text" lines={3} />;
    case "error":
      return (
        <Text variant="body-sm" tone="ink-muted">
          {statusText("dataError", "ko")}
        </Text>
      );
    case "ready":
      return <JobTable view={state.data} runs={runs} />;
  }
};

export const DataStatusCard = (props: {
  readonly load: () => Promise<Result<DataStatusView, IpcFailure>>;
  readonly jobs: JobRunClient;
}): ReactElement => (
  <Card title={statusText("dataTitle", "ko")}>
    <Stack gap="space-3">
      <Text variant="caption" tone="ink-muted">
        {statusText("dataIntro", "ko")}
      </Text>
      <Body load={props.load} jobs={props.jobs} />
    </Stack>
  </Card>
);
