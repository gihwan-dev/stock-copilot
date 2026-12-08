import type { ReactElement } from "react";
import {
  Card,
  DataText,
  Inline,
  Money,
  Percent,
  PriceChange,
  Quantity,
  Stack,
  Table,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type { HoldingRow, HoldingStopView } from "../../../shared/ipc";
import type { EntityId, UiText } from "../../../shared/lib";
import { portfolioText, type PortfolioMessageKey } from "../messages";
import {
  stopOf,
  type HoldingStopsState,
  type StopCellState,
} from "../model/portfolio";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

const standingKeys = {
  holding: "stopGapLabel",
  "price-below": "stopPriceBelow",
  breached: "stopBreached",
} as const satisfies Record<HoldingStopView["standing"], PortfolioMessageKey>;

const storedStandingKeys = {
  holding: "stopStoredGapLabel",
  "price-below": "stopStoredPriceBelow",
  breached: "stopBreached",
} as const satisfies Record<HoldingStopView["standing"], PortfolioMessageKey>;

const pendingKeys = {
  loading: "stopLoading",
  failed: "stopLoadFailed",
  "no-entry": "stopNoEntry",
  unavailable: "stopUnavailable",
} as const satisfies Record<
  Exclude<StopCellState["kind"], "ready">,
  PortfolioMessageKey
>;

const StopCell = (props: { readonly state: StopCellState }): ReactElement => {
  if (props.state.kind !== "ready") {
    return (
      <Text variant="caption" tone="ink-muted">
        {portfolioText(pendingKeys[props.state.kind], "ko")}
      </Text>
    );
  }
  const { stop, storedAt } = props.state;
  const labels = storedAt === undefined ? standingKeys : storedStandingKeys;
  const stamp =
    storedAt === undefined
      ? []
      : [
          <Inline key="stored" gap="space-1" align="center">
            <Text variant="caption" tone="ink-muted">
              {portfolioText("stopStoredAt", "ko")}
            </Text>
            <TimestampText value={storedAt} />
          </Inline>,
        ];
  return (
    <Stack gap="space-1">
      {[
        <Money key="line" value={stop.line} />,
        <Inline key="gap" gap="space-1" align="center">
          <Text
            variant="caption"
            tone={stop.standing === "holding" ? "ink-muted" : "alert"}
          >
            {portfolioText(labels[stop.standing], "ko")}
          </Text>
          <Percent value={stop.gapRate} />
        </Inline>,
        ...stamp,
      ]}
    </Stack>
  );
};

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
      <StopCell state={stopOf(props.stops, props.row.id)} />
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
export const HoldingsCard = (props: {
  readonly holdings: readonly HoldingRow[];
  readonly stops: HoldingStopsState;
  readonly onOpenInstrument: (symbol: EntityId) => void;
  readonly onOpenTransactions: () => void;
}): ReactElement => (
  <Card
    title={portfolioText("holdingsTitle", "ko")}
    layout="flow"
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
