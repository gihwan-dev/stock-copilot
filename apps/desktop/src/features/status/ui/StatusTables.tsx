import type { ReactElement } from "react";
import {
  Badge,
  Card,
  ChartNumber,
  DataText,
  Inline,
  Stack,
  StatusBar,
  Table,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type {
  AiUsageRow,
  CheckRecord,
  OrderReconciliationIssue,
  OrderReconciliationStatus,
  OrderReconciliationView,
} from "../../../shared/ipc";
import { statusText, type StatusMessageKey } from "../messages";
export { ParseDropsCard } from "./ParseDropsCard";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

export const RecordsCard = (props: {
  readonly records: readonly CheckRecord[];
}): ReactElement => (
  <Card title={statusText("recordsTitle", "ko")}>
    {props.records.length === 0 ? (
      <TableRoot empty={statusText("recordsEmpty", "ko")} />
    ) : (
      <TableRoot dense="dense">
        <TableHead>
          <TableRow>
            <TableHeader>{statusText("recordAt", "ko")}</TableHeader>
            <TableHeader>{statusText("recordCheck", "ko")}</TableHeader>
            <TableHeader>{statusText("recordDetail", "ko")}</TableHeader>
          </TableRow>
        </TableHead>
        <TableBody>
          {props.records.map((record): ReactElement => (
            <TableRow key={record.id}>
              <TableRowHeader wrap="nowrap">
                <TimestampText
                  value={record.at}
                  variant="body-sm"
                  freshness="record"
                />
              </TableRowHeader>
              <TableCell wrap="wrap">
                <DataText value={record.check} variant="body-sm" />
              </TableCell>
              <TableCell wrap="wrap">
                <DataText value={record.detail} variant="body-sm" />
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </TableRoot>
    )}
  </Card>
);

export const UsageCard = (props: {
  readonly usage: readonly AiUsageRow[];
}): ReactElement => (
  <Card title={statusText("usageTitle", "ko")}>
    {props.usage.length === 0 ? (
      <TableRoot empty={statusText("usageEmpty", "ko")} />
    ) : (
      <TableRoot dense="dense">
        <TableHead>
          <TableRow>
            <TableHeader>{statusText("usageTask", "ko")}</TableHeader>
            <TableHeader align="end">
              {statusText("usageTokens", "ko")}
            </TableHeader>
            <TableHeader align="end">
              {statusText("usageSeconds", "ko")}
            </TableHeader>
          </TableRow>
        </TableHead>
        <TableBody>
          {props.usage.map((row): ReactElement => (
            <TableRow key={row.id}>
              <TableRowHeader>
                <DataText value={row.task} variant="body-sm" />
              </TableRowHeader>
              <TableCell align="end">
                <ChartNumber value={row.tokens} />
              </TableCell>
              <TableCell align="end">
                <ChartNumber value={row.seconds} />
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </TableRoot>
    )}
  </Card>
);

const reconciliationSummaryKeys = {
  consistent: "reconciliationConsistent",
  mismatched: "reconciliationMismatched",
  incomplete: "reconciliationIncomplete",
  failed: "reconciliationFailed",
} as const satisfies Record<OrderReconciliationStatus, StatusMessageKey>;

const reconciliationBadgeKeys = {
  consistent: "reconciliationBadgeConsistent",
  mismatched: "reconciliationBadgeMismatched",
  incomplete: "reconciliationBadgeIncomplete",
  failed: "reconciliationBadgeFailed",
} as const satisfies Record<OrderReconciliationStatus, StatusMessageKey>;

const reconciliationTone = (
  status: OrderReconciliationStatus,
): "neutral" | "primary" | "alert" => {
  switch (status) {
    case "consistent":
      return "primary";
    case "mismatched":
    case "failed":
      return "alert";
    case "incomplete":
      return "neutral";
  }
};

const reconciliationIssues = (
  issues: readonly OrderReconciliationIssue[],
): ReactElement => (
  <TableRoot
    dense="dense"
    caption={statusText("reconciliationIssuesCaption", "ko")}
  >
    <TableHead>
      <TableRow>
        <TableHeader>{statusText("reconciliationOrderId", "ko")}</TableHeader>
        <TableHeader>{statusText("reconciliationDetail", "ko")}</TableHeader>
      </TableRow>
    </TableHead>
    <TableBody>
      {issues.map((issue): ReactElement => (
        <TableRow key={issue.id}>
          <TableRowHeader wrap="wrap">
            <DataText value={issue.orderId} variant="code" />
          </TableRowHeader>
          <TableCell wrap="wrap">
            <DataText value={issue.detail} variant="body-sm" />
          </TableCell>
        </TableRow>
      ))}
    </TableBody>
  </TableRoot>
);

const reconciliationSummary = (
  status: OrderReconciliationStatus,
): ReactElement => {
  const copy = statusText(reconciliationSummaryKeys[status], "ko");
  if (status === "mismatched")
    return <StatusBar tone="error">{copy}</StatusBar>;
  if (status === "failed") return <StatusBar tone="warning">{copy}</StatusBar>;
  return <Text variant="body-sm">{copy}</Text>;
};

export const OrderReconciliationCard = (props: {
  readonly reconciliation: OrderReconciliationView | undefined;
}): ReactElement => (
  <Card title={statusText("reconciliationTitle", "ko")}>
    {props.reconciliation === undefined ? (
      <TableRoot empty={statusText("reconciliationEmpty", "ko")} />
    ) : (
      <Stack gap="space-3">
        <Inline gap="space-2" align="center" wrap="wrap">
          <Badge tone={reconciliationTone(props.reconciliation.status)}>
            {statusText(
              reconciliationBadgeKeys[props.reconciliation.status],
              "ko",
            )}
          </Badge>
          <Text variant="caption" tone="ink-muted">
            {statusText("reconciliationCheckedAt", "ko")}
          </Text>
          <TimestampText
            value={props.reconciliation.checkedAt}
            variant="body-sm"
            freshness="record"
          />
        </Inline>
        {reconciliationSummary(props.reconciliation.status)}
        {props.reconciliation.issues.length === 0
          ? []
          : reconciliationIssues(props.reconciliation.issues)}
      </Stack>
    )}
  </Card>
);
