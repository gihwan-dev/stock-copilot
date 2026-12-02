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
import { useDataStatus } from "../model/data-status";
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
    <TimestampText value={props.at} variant="body-sm" />
  );

const JobRow = (props: {
  readonly row: DataJobStatus;
  readonly state: JobRowState;
  readonly onRun: () => void;
  readonly onCancel: () => void;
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
          <TableHeader>{statusText("dataRunColumn", "ko")}</TableHeader>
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
