import type { ReactElement } from "react";
import {
  Card,
  ChartNumber,
  DataText,
  Table,
  TimestampText,
} from "../../../shared/ds";
import type { ParseDropRow } from "../../../shared/ipc";
import { statusText } from "../messages";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

export const ParseDropsCard = (props: {
  readonly parseDrops: readonly ParseDropRow[];
}): ReactElement => (
  <Card title={statusText("parseDropsTitle", "ko")}>
    {props.parseDrops.length === 0 ? (
      <TableRoot empty={statusText("parseDropsEmpty", "ko")} />
    ) : (
      <TableRoot dense="dense">
        <TableHead>
          <TableRow>
            <TableHeader>{statusText("parseDropSource", "ko")}</TableHeader>
            <TableHeader>{statusText("parseDropStage", "ko")}</TableHeader>
            <TableHeader>{statusText("parseDropReason", "ko")}</TableHeader>
            <TableHeader align="end">
              {statusText("parseDropCount", "ko")}
            </TableHeader>
            <TableHeader>{statusText("parseDropLastSeen", "ko")}</TableHeader>
          </TableRow>
        </TableHead>
        <TableBody>
          {props.parseDrops.map((row): ReactElement => (
            <TableRow key={row.id}>
              <TableRowHeader>
                <DataText value={row.source} variant="body-sm" />
              </TableRowHeader>
              <TableCell>
                <DataText value={row.stage} variant="body-sm" />
              </TableCell>
              <TableCell>
                <DataText value={row.reason} variant="body-sm" />
              </TableCell>
              <TableCell align="end">
                <ChartNumber value={row.droppedCount} />
              </TableCell>
              <TableCell>
                <TimestampText
                  value={row.lastSeenAt}
                  variant="body-sm"
                  freshness="record"
                />
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </TableRoot>
    )}
  </Card>
);
