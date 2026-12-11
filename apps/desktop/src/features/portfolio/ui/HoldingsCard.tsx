import type { ReactElement } from "react";
import {
  Card,
  DataText,
  Money,
  PriceChange,
  Quantity,
  Stack,
  Table,
  TimestampText,
} from "../../../shared/ds";
import type { HoldingRow } from "../../../shared/ipc";
import type { EntityId, Timestamp, UiText } from "../../../shared/lib";
import { portfolioText } from "../messages";
import {
  stopOf,
  type HoldingStopsState,
  type RefetchPhase,
} from "../model/portfolio";
import { HoldingStopCell } from "./HoldingStopCell";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

const Row = (props: {
  readonly open: (symbol: EntityId) => void;
  readonly row: HoldingRow;
  readonly stops: HoldingStopsState;
}): ReactElement => (
  <TableRow context={{ label: props.row.name, scopeKind: "item" }}>
    <TableRowHeader>
      <Stack gap="space-1">
        <DataText
          value={props.row.name}
          variant="emphasis"
          alert={
            props.row.trading === "suspended"
              ? portfolioText("tradingSuspended", "ko")
              : undefined
          }
          onPress={(): void => {
            props.open(props.row.id);
          }}
        />
        <DataText value={props.row.ticker} variant="code" />
        {props.row.observedAt === undefined ? (
          []
        ) : (
          <TimestampText value={props.row.observedAt} variant="caption" />
        )}
      </Stack>
    </TableRowHeader>
    <TableCell align="end">
      <Quantity value={props.row.quantity} />
    </TableCell>
    <TableCell align="end">
      <Money value={props.row.value} emphasis="value" />
    </TableCell>
    <TableCell align="end">
      <PriceChange
        layout="stacked"
        amount={props.row.profit.amount}
        rate={props.row.profit.rate}
        direction={props.row.profit.direction}
      />
    </TableCell>
    <TableCell align="end">
      <HoldingStopCell state={stopOf(props.stops, props.row.id)} />
    </TableCell>
  </TableRow>
);

type PositionsProps = {
  readonly holdings: readonly HoldingRow[];
  readonly open: (symbol: EntityId) => void;
  readonly stops: HoldingStopsState;
};
const GroupRows = (
  props: PositionsProps & { readonly label?: UiText },
): ReactElement => (
  <TableBody group={props.label}>
    {props.holdings.map((row): ReactElement => (
      <Row key={row.id} open={props.open} row={row} stops={props.stops} />
    ))}
  </TableBody>
);
const PositionTables = (props: PositionsProps): ReactElement => {
  const won = props.holdings.filter((row) => row.value.currency === "KRW");
  const dollars = props.holdings.filter((row) => row.value.currency === "USD");
  return (
    <TableRoot frame="positions">
      <TableHead>
        <TableRow>
          <TableHeader>{portfolioText("nameColumn", "ko")}</TableHeader>
          <TableHeader align="end">
            {portfolioText("quantityColumn", "ko")}
          </TableHeader>
          <TableHeader align="end">
            {portfolioText("valueColumn", "ko")}
          </TableHeader>
          <TableHeader align="end">
            {portfolioText("profitColumn", "ko")}
          </TableHeader>
          <TableHeader align="end">
            {portfolioText("stopColumn", "ko")}
          </TableHeader>
        </TableRow>
      </TableHead>

      {dollars.length === 0 ? (
        <GroupRows
          holdings={props.holdings}
          open={props.open}
          stops={props.stops}
        />
      ) : (
        <>
          {won.length === 0 ? null : (
            <GroupRows
              holdings={won}
              open={props.open}
              stops={props.stops}
              label={portfolioText("wonPositions", "ko")}
            />
          )}
          <GroupRows
            key="USD"
            holdings={dollars}
            open={props.open}
            stops={props.stops}
            label={portfolioText("dollarPositions", "ko")}
          />
        </>
      )}
    </TableRoot>
  );
};
const oldestObservedAt = (
  holdings: readonly HoldingRow[],
  recordedAt: Timestamp | undefined,
): Timestamp | undefined =>
  holdings.reduce<Timestamp | undefined>((oldest, row) => {
    if (row.observedAt === undefined) return oldest;
    return oldest === undefined || row.observedAt < oldest
      ? row.observedAt
      : oldest;
  }, undefined) ?? recordedAt;

const cardTimestamp = (
  holdings: readonly HoldingRow[],
  stops: HoldingStopsState,
  recordedAt: Timestamp | undefined,
): ReactElement | undefined => {
  const observedAt = oldestObservedAt(holdings, recordedAt);
  if (observedAt !== undefined) {
    return <TimestampText value={observedAt} />;
  }
  const checkedAt = stops.status === "ready" ? stops.data.checkedAt : undefined;
  return checkedAt === undefined ? undefined : (
    <TimestampText value={checkedAt} freshness="record" />
  );
};

export const HoldingsStamp = (props: {
  readonly holdings: readonly HoldingRow[];
  readonly stops: HoldingStopsState;
  readonly recordedAt: Timestamp | undefined;
}): ReactElement | null =>
  cardTimestamp(props.holdings, props.stops, props.recordedAt) ?? null;

export const HoldingsCard = (props: {
  readonly holdings: readonly HoldingRow[];
  readonly stops: HoldingStopsState;
  readonly recordedAt?: Timestamp | undefined;
  readonly refetchPhase?: RefetchPhase | undefined;
  readonly onOpenInstrument: (symbol: EntityId) => void;
  readonly onOpenTransactions: () => void;
}): ReactElement => (
  <Card
    title={portfolioText("holdingsTitle", "ko")}
    lead="frame"
    layout="flow"
    meta={cardTimestamp(props.holdings, props.stops, props.recordedAt)}
    activity={{
      phase: props.refetchPhase ?? "idle",
      label: portfolioText("refreshingStops", "ko"),
    }}
    actions={{
      label: portfolioText("openTransactions", "ko"),
      onPress: props.onOpenTransactions,
    }}
  >
    {props.holdings.length === 0 ? (
      <TableRoot
        frame="embedded"
        empty={portfolioText("holdingsEmpty", "ko")}
      />
    ) : (
      <PositionTables
        holdings={props.holdings}
        open={props.onOpenInstrument}
        stops={props.stops}
      />
    )}
  </Card>
);
