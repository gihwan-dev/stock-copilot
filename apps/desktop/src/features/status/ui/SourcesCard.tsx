import type { ReactElement } from "react";
import { Card, DataText, Table, TimestampText } from "../../../shared/ds";
import type { SourceStatus } from "../../../shared/ipc";
import type { Timestamp } from "../../../shared/lib";
import { statusText } from "../messages";
import type { StatusRefetchPhase } from "../model/status";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

export const SourcesCard = (props: {
  readonly sources: readonly SourceStatus[];
  readonly checkedAt?: Timestamp | undefined;
  readonly refetchPhase?: StatusRefetchPhase | undefined;
}): ReactElement => (
  <Card
    title={statusText("sourcesTitle", "ko")}
    meta={
      props.checkedAt === undefined ? undefined : (
        <TimestampText value={props.checkedAt} freshness="record" />
      )
    }
    activity={{
      phase: props.refetchPhase ?? "idle",
      label: statusText("refreshing", "ko"),
    }}
  >
    {props.sources.length === 0 ? (
      <TableRoot empty={statusText("sourcesEmpty", "ko")} />
    ) : (
      <TableRoot dense="dense">
        <TableHead>
          <TableRow>
            <TableHeader>{statusText("sourceName", "ko")}</TableHeader>
            <TableHeader>{statusText("sourceLastSuccess", "ko")}</TableHeader>
          </TableRow>
        </TableHead>
        <TableBody>
          {props.sources.map((source): ReactElement => (
            <TableRow key={source.id}>
              <TableRowHeader>
                <DataText value={source.name} variant="body-sm" />
              </TableRowHeader>
              <TableCell>
                {source.lastSuccess === undefined ? (
                  statusText("sourceNever", "ko")
                ) : (
                  <TimestampText
                    value={source.lastSuccess}
                    variant="body-sm"
                    freshness="record"
                  />
                )}
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </TableRoot>
    )}
  </Card>
);
