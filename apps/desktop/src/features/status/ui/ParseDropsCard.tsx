import type { ReactElement } from "react";
import {
  Badge,
  Card,
  ChartNumber,
  DataText,
  Inline,
  Table,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type { ParseDropRow } from "../../../shared/ipc";
import { parseChartDecimal, type ChartDecimal } from "../../../shared/lib";
import { statusText } from "../messages";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

const parseDropKindCount = (
  rows: readonly ParseDropRow[],
): ChartDecimal | undefined => {
  const parsed = parseChartDecimal(String(rows.length));
  return parsed.kind === "ok" ? parsed.value : undefined;
};

const ParseDropsMeta = (props: {
  readonly parseDrops: readonly ParseDropRow[];
  readonly totalDropped?: ChartDecimal | undefined;
}): ReactElement => {
  const kindCount = parseDropKindCount(props.parseDrops);
  return (
    <Inline gap="space-2" align="center" wrap="wrap">
      <Badge tone="alert">{statusText("parseDropsBadge", "ko")}</Badge>
      <Inline gap="space-1" align="center">
        {kindCount === undefined ? (
          []
        ) : (
          <DataText value={kindCount} variant="caption" />
        )}
        <Text as="span" variant="caption" tone="ink-muted">
          {statusText("parseDropsKindsUnit", "ko")}
        </Text>
        {props.totalDropped === undefined ? (
          []
        ) : (
          <Inline gap="space-1" align="center">
            <Text as="span" variant="caption" tone="ink-muted">
              {statusText("parseDropsSummarySep", "ko")}
            </Text>
            <ChartNumber value={props.totalDropped} />
            <Text as="span" variant="caption" tone="ink-muted">
              {statusText("parseDropsCountUnit", "ko")}
            </Text>
          </Inline>
        )}
      </Inline>
    </Inline>
  );
};

const ParseDropTableRow = (props: {
  readonly row: ParseDropRow;
}): ReactElement => (
  <TableRow>
    <TableRowHeader wrap="wrap">
      <DataText value={props.row.source} variant="body-sm" />
    </TableRowHeader>
    <TableCell wrap="wrap">
      <DataText value={props.row.stage} variant="body-sm" />
    </TableCell>
    <TableCell wrap="wrap">
      <DataText value={props.row.reason} variant="body-sm" />
    </TableCell>
    <TableCell wrap="wrap">
      {props.row.detail === undefined ? (
        <Text as="span" variant="body-sm" tone="ink-muted">
          {statusText("parseDropDetailEmpty", "ko")}
        </Text>
      ) : (
        <DataText value={props.row.detail} variant="caption" />
      )}
    </TableCell>
    <TableCell align="end" wrap="nowrap">
      <ChartNumber value={props.row.droppedCount} />
    </TableCell>
    <TableCell align="end" wrap="nowrap">
      <TimestampText
        value={props.row.lastSeenAt}
        variant="body-sm"
        freshness="record"
      />
    </TableCell>
  </TableRow>
);

export const ParseDropsCard = (props: {
  readonly parseDrops: readonly ParseDropRow[];
  readonly totalDropped?: ChartDecimal | undefined;
}): ReactElement => (
  <Card
    title={statusText("parseDropsTitle", "ko")}
    meta={
      props.parseDrops.length === 0 ? undefined : (
        <ParseDropsMeta
          parseDrops={props.parseDrops}
          totalDropped={props.totalDropped}
        />
      )
    }
  >
    {props.parseDrops.length === 0 ? (
      <TableRoot empty={statusText("parseDropsEmpty", "ko")} />
    ) : (
      <TableRoot caption={statusText("parseDropsTitle", "ko")} dense="dense">
        <TableHead>
          <TableRow>
            <TableHeader>{statusText("parseDropSource", "ko")}</TableHeader>
            <TableHeader>{statusText("parseDropStage", "ko")}</TableHeader>
            <TableHeader>{statusText("parseDropReason", "ko")}</TableHeader>
            <TableHeader>{statusText("parseDropDetail", "ko")}</TableHeader>
            <TableHeader align="end">
              {statusText("parseDropCount", "ko")}
            </TableHeader>
            <TableHeader align="end">
              {statusText("parseDropLastSeen", "ko")}
            </TableHeader>
          </TableRow>
        </TableHead>
        <TableBody>
          {props.parseDrops.map((row): ReactElement => (
            <ParseDropTableRow key={row.id} row={row} />
          ))}
        </TableBody>
      </TableRoot>
    )}
  </Card>
);
