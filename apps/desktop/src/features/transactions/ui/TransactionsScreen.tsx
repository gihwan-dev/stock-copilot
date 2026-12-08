import type { ReactElement } from "react";
import {
  Badge,
  Card,
  DataText,
  EmptyState,
  Grid,
  GridItem,
  Inline,
  Money,
  Page,
  Quantity,
  Skeleton,
  Stack,
  Table,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type {
  ScreenSources,
  TransactionKind,
  TransactionRow,
  TransactionsView,
} from "../../../shared/ipc";
import type { UiText } from "../../../shared/lib";
import { transactionsText, type TransactionsMessageKey } from "../messages";
import {
  useTransactions,
  type TransactionsRefetchPhase,
} from "../model/transactions";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

const kindKeys = {
  buy: "kindBuy",
  sell: "kindSell",
  dividend: "kindDividend",
  deposit: "kindDeposit",
  withdrawal: "kindWithdrawal",
  fee: "kindFee",
  other: "kindOther",
} as const satisfies Record<TransactionKind, TransactionsMessageKey>;

const Row = (props: { readonly row: TransactionRow }): ReactElement => (
  <TableRow context={{ label: props.row.name, scopeKind: "item" }}>
    <TableRowHeader wrap="nowrap">
      <TimestampText
        value={props.row.settledAt}
        variant="body-sm"
        freshness="record"
      />
    </TableRowHeader>
    <TableCell wrap="wrap">
      <DataText value={props.row.name} variant="body-sm" />
    </TableCell>
    <TableCell wrap="nowrap">
      {transactionsText(kindKeys[props.row.kind], "ko")}
    </TableCell>
    <TableCell align="end">
      {props.row.quantity === undefined ? (
        transactionsText("noQuantity", "ko")
      ) : (
        <Quantity value={props.row.quantity} />
      )}
    </TableCell>
    <TableCell align="end">
      <Money value={props.row.amount} />
    </TableCell>
    <TableCell wrap="nowrap">
      {props.row.presence === "vanished" ? (
        <Badge tone="alert">{transactionsText("vanished", "ko")}</Badge>
      ) : (
        <Stack gap="space-1">{[]}</Stack>
      )}
    </TableCell>
  </TableRow>
);

const TransactionsTable = (props: {
  readonly view: TransactionsView;
  readonly refetchPhase: TransactionsRefetchPhase;
}): ReactElement => (
  <Grid layout="fill-row">
    <GridItem span={12}>
      <Card
        layout="fill"
        title={transactionsText("tableCaption", "ko")}
        meta={
          <Inline gap="space-1" align="center">
            <Text variant="caption" tone="ink-muted">
              {transactionsText("recordedAt", "ko")}
            </Text>
            <TimestampText value={props.view.recordedAt} freshness="market" />
          </Inline>
        }
        activity={{
          phase: props.refetchPhase,
          label: transactionsText("refreshing", "ko"),
        }}
      >
        <TransactionsContent view={props.view} />
      </Card>
    </GridItem>
  </Grid>
);

const TransactionsContent = (props: {
  readonly view: TransactionsView;
}): ReactElement => (
  <Stack gap="space-3">
    <TableRoot caption={transactionsText("tableCaption", "ko")}>
      <TableHead>
        <TableRow>
          <TableHeader>{transactionsText("dateColumn", "ko")}</TableHeader>
          <TableHeader>{transactionsText("nameColumn", "ko")}</TableHeader>
          <TableHeader>{transactionsText("kindColumn", "ko")}</TableHeader>
          <TableHeader align="end">
            {transactionsText("quantityColumn", "ko")}
          </TableHeader>
          <TableHeader align="end">
            {transactionsText("amountColumn", "ko")}
          </TableHeader>
          <TableHeader>{transactionsText("stateColumn", "ko")}</TableHeader>
        </TableRow>
      </TableHead>
      <TableBody>
        {props.view.rows.map((row): ReactElement => (
          <Row key={row.id} row={row} />
        ))}
      </TableBody>
    </TableRoot>
    <Text variant="caption" tone="ink-muted">
      {transactionsText("vanishedNotice", "ko")}
    </Text>
  </Stack>
);

const TransactionsBody = (props: {
  readonly load: ScreenSources["transactions"];
}): ReactElement => {
  const transactions = useTransactions(props.load);
  switch (transactions.view.status) {
    case "loading":
      return (
        <Card title={transactionsText("loadingTitle", "ko")}>
          <Skeleton variant="text" lines={3} />
        </Card>
      );
    case "empty":
      return (
        <EmptyState title={transactionsText("emptyTitle", "ko")}>
          {transactionsText("emptyBody", "ko")}
        </EmptyState>
      );
    case "error":
      return (
        <EmptyState
          title={transactionsText("errorTitle", "ko")}
          action={{
            label: transactionsText("retry", "ko"),
            onPress: transactions.retry,
          }}
        />
      );
    case "ready":
      return (
        <TransactionsTable
          view={transactions.view.data}
          refetchPhase={transactions.phase}
        />
      );
  }
};

export const TransactionsScreen = (props: {
  readonly load: ScreenSources["transactions"];
  readonly headerOverlay?:
    | {
        readonly label: UiText;
        readonly icon?:
          "plug" | "refresh-cw" | "clock" | "circle-alert" | undefined;
        readonly trigger: ReactElement;
        readonly content: ReactElement;
        readonly visibility: "open" | "closed";
        readonly onChange: (value: "open" | "closed") => void;
      }
    | undefined;
  readonly onBack: () => void;
}): ReactElement => (
  <Page
    title={transactionsText("title", "ko")}
    headerOverlay={props.headerOverlay}
    layout="fill"
    actions={{
      label: transactionsText("backToHome", "ko"),
      onPress: props.onBack,
    }}
  >
    <TransactionsBody load={props.load} />
  </Page>
);
