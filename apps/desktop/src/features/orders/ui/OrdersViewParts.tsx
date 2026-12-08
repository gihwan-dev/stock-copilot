import type { ReactElement } from "react";
import {
  Badge,
  Card,
  DataText,
  EmptyState,
  Inline,
  Money,
  Quantity,
  Skeleton,
  Stack,
  StatusBar,
  Table,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type {
  OrderHistoryRow,
  OrderHistoryView,
  OrderSide,
  OrderStatus,
} from "../../../shared/ipc";
import { ordersText, type OrdersMessageKey } from "../messages";
import type { OrdersScreenState } from "../model/orders";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

const sideKeys = {
  buy: "sideBuy",
  sell: "sideSell",
} as const satisfies Record<OrderSide, OrdersMessageKey>;

const statusKeys = {
  pending: "statusPending",
  "partial-filled": "statusPartialFilled",
  filled: "statusFilled",
  canceled: "statusCanceled",
  rejected: "statusRejected",
  replaced: "statusReplaced",
  unknown: "statusUnknown",
} as const satisfies Record<OrderStatus, OrdersMessageKey>;

const statusTone = (status: OrderStatus): "neutral" | "primary" | "alert" => {
  switch (status) {
    case "filled":
    case "pending":
    case "partial-filled":
      return "primary";
    case "rejected":
    case "unknown":
      return "alert";
    case "canceled":
    case "replaced":
      return "neutral";
  }
};

const Row = (props: { readonly row: OrderHistoryRow }): ReactElement => (
  <TableRow>
    <TableRowHeader>
      <TimestampText value={props.row.orderedAt} variant="body-sm" />
    </TableRowHeader>
    <TableCell>
      <Inline gap="space-2" align="center" wrap="wrap">
        <DataText value={props.row.name} variant="body-sm" />
        <DataText value={props.row.symbol} variant="code" />
      </Inline>
    </TableCell>
    <TableCell>{ordersText(sideKeys[props.row.side], "ko")}</TableCell>
    <TableCell align="end">
      <Quantity value={props.row.quantity} />
    </TableCell>
    <TableCell align="end">
      <Quantity value={props.row.filledQuantity} />
    </TableCell>
    <TableCell align="end">
      {props.row.price === undefined ? (
        ordersText("noValue", "ko")
      ) : (
        <Money value={props.row.price} />
      )}
    </TableCell>
    <TableCell align="end">
      {props.row.filledAmount === undefined ? (
        ordersText("noValue", "ko")
      ) : (
        <Money value={props.row.filledAmount} />
      )}
    </TableCell>
    <TableCell>
      <Badge tone={statusTone(props.row.status)}>
        {ordersText(statusKeys[props.row.status], "ko")}
      </Badge>
    </TableCell>
  </TableRow>
);

const OrdersTable = (props: {
  readonly rows: readonly OrderHistoryRow[];
}): ReactElement => (
  <TableRoot caption={ordersText("tableCaption", "ko")}>
    <TableHead>
      <TableRow>
        <TableHeader>{ordersText("orderedAtColumn", "ko")}</TableHeader>
        <TableHeader>{ordersText("nameColumn", "ko")}</TableHeader>
        <TableHeader>{ordersText("sideColumn", "ko")}</TableHeader>
        <TableHeader align="end">
          {ordersText("quantityColumn", "ko")}
        </TableHeader>
        <TableHeader align="end">
          {ordersText("filledQuantityColumn", "ko")}
        </TableHeader>
        <TableHeader align="end">{ordersText("priceColumn", "ko")}</TableHeader>
        <TableHeader align="end">
          {ordersText("amountColumn", "ko")}
        </TableHeader>
        <TableHeader>{ordersText("statusColumn", "ko")}</TableHeader>
      </TableRow>
    </TableHead>
    <TableBody>
      {props.rows.map((row): ReactElement => (
        <Row key={row.id} row={row} />
      ))}
    </TableBody>
  </TableRoot>
);

const ordersContent = (view: OrderHistoryView): ReactElement => (
  <Stack gap="space-3">
    <Inline gap="space-2" align="center" wrap="wrap">
      <Text variant="caption" tone="ink-muted">
        {ordersText("recordedAt", "ko")}
      </Text>
      <TimestampText value={view.recordedAt} />
    </Inline>
    {view.refresh === "partial-failure" ? (
      <StatusBar tone="warning">
        {ordersText("partialRefreshNotice", "ko")}
      </StatusBar>
    ) : (
      []
    )}
    {view.rows.length === 0 ? (
      <EmptyState title={ordersText("emptyTitle", "ko")}>
        {ordersText("emptyBody", "ko")}
      </EmptyState>
    ) : (
      <OrdersTable rows={view.rows} />
    )}
    <Text variant="caption" tone="ink-muted">
      {ordersText("readOnlyNotice", "ko")}
    </Text>
  </Stack>
);

export const OrdersStateBody = (props: {
  readonly view: OrdersScreenState;
  readonly retry: () => void;
}): ReactElement => {
  switch (props.view.status) {
    case "loading":
      return (
        <Card title={ordersText("loadingTitle", "ko")}>
          <Skeleton variant="text" lines={3} />
        </Card>
      );
    case "empty":
      return (
        <EmptyState title={ordersText("emptyTitle", "ko")}>
          {ordersText("emptyBody", "ko")}
        </EmptyState>
      );
    case "error":
      return (
        <EmptyState
          title={ordersText("errorTitle", "ko")}
          action={{
            label: ordersText("retry", "ko"),
            onPress: props.retry,
          }}
        >
          {ordersText("errorBody", "ko")}
        </EmptyState>
      );
    case "ready":
      return ordersContent(props.view.data);
  }
};
