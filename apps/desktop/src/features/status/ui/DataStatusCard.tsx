import type { ReactElement } from "react";
import {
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
import { useDataStatus, type DataStatusState } from "../model/data-status";
import { useJobRuns, type JobRunControl } from "../model/job-activity";
import type { JobRowState } from "../model/job-rows";
import { RunAction, RunState } from "./JobRunCells";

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
    <TimestampText value={props.at} variant="body-sm" freshness="record" />
  );

const JobRow = (props: {
  readonly row: DataJobStatus;
  readonly state: JobRowState;
  readonly onRun: () => void;
  readonly onCancel: () => void;
}): ReactElement => (
  <TableRow>
    <TableRowHeader wrap="wrap">
      {statusText(`job.${props.row.job}`, "ko")}
    </TableRowHeader>
    <TableCell wrap="nowrap">
      <When at={props.row.lastSuccess} missing="dataNever" />
    </TableCell>
    <TableCell wrap="nowrap">
      <When at={props.row.nextRun} missing="dataNoSchedule" />
    </TableCell>
    <TableCell wrap="wrap">
      <RunState row={props.row} state={props.state} />
    </TableCell>
    <TableCell align="end" wrap="nowrap">
      <RunAction
        state={props.state}
        onRun={props.onRun}
        onCancel={props.onCancel}
      />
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
          <TableHeader align="end">
            {statusText("dataRunColumn", "ko")}
          </TableHeader>
        </TableRow>
      </TableHead>
      <TableBody>
        {props.view.jobs.map((row): ReactElement => (
          <JobRow
            key={row.job}
            row={row}
            state={props.runs.stateOf(row)}
            onRun={(): void => {
              props.runs.run(row);
            }}
            onCancel={(): void => {
              props.runs.cancel(row);
            }}
          />
        ))}
      </TableBody>
    </TableRoot>
  );

const Body = (props: {
  readonly state: DataStatusState;
  readonly jobs: JobRunClient;
}): ReactElement => {
  const runs = useJobRuns(props.jobs);
  switch (props.state.status) {
    case "loading":
      return <Skeleton variant="text" lines={3} />;
    case "error":
      return (
        <Text variant="body-sm" tone="ink-muted">
          {statusText("dataError", "ko")}
        </Text>
      );
    case "ready":
      return <JobTable view={props.state.data} runs={runs} />;
  }
};

export const DataStatusCard = (props: {
  readonly load: () => Promise<Result<DataStatusView, IpcFailure>>;
  readonly jobs: JobRunClient;
}): ReactElement => {
  const { state, phase } = useDataStatus(props.load);
  const checkedAt = state.status === "ready" ? state.data.checkedAt : undefined;
  return (
    <Card
      title={statusText("dataTitle", "ko")}
      meta={
        checkedAt === undefined ? undefined : (
          <TimestampText value={checkedAt} freshness="record" />
        )
      }
      activity={{ phase, label: statusText("refreshing", "ko") }}
    >
      <Stack gap="space-3">
        <Text variant="caption" tone="ink-muted">
          {statusText("dataIntro", "ko")}
        </Text>
        <Body state={state} jobs={props.jobs} />
      </Stack>
    </Card>
  );
};
