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
  SourceStatus,
} from "../../../shared/ipc";
import { statusText, type StatusMessageKey } from "../messages";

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
              <TableRowHeader>
                <TimestampText value={record.at} variant="body-sm" />
              </TableRowHeader>
              <TableCell>
                <DataText value={record.check} variant="body-sm" />
              </TableCell>
              <TableCell>
                <DataText value={record.detail} variant="body-sm" />
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </TableRoot>
    )}
  </Card>
);

export const SourcesCard = (props: {
  readonly sources: readonly SourceStatus[];
}): ReactElement => (
  <Card title={statusText("sourcesTitle", "ko")}>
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
                  <TimestampText value={source.lastSuccess} variant="body-sm" />
                )}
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

const ReconciliationIssuesTable = (props: {
  readonly issues: readonly OrderReconciliationIssue[];
}): ReactElement => (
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
      {props.issues.map((issue): ReactElement => (
        <TableRow key={issue.id}>
          <TableRowHeader>
            <DataText value={issue.orderId} variant="code" />
          </TableRowHeader>
          <TableCell>
            <DataText value={issue.detail} variant="body-sm" />
          </TableCell>
        </TableRow>
      ))}
    </TableBody>
  </TableRoot>
);

const ReconciliationSummary = (props: {
  readonly status: OrderReconciliationStatus;
}): ReactElement => {
  const copy = statusText(reconciliationSummaryKeys[props.status], "ko");
  if (props.status === "mismatched")
    return <StatusBar tone="error">{copy}</StatusBar>;
  if (props.status === "failed")
    return <StatusBar tone="warning">{copy}</StatusBar>;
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
          />
        </Inline>
        <ReconciliationSummary status={props.reconciliation.status} />
        {props.reconciliation.issues.length === 0 ? (
          []
        ) : (
          <ReconciliationIssuesTable issues={props.reconciliation.issues} />
        )}
      </Stack>
    )}
  </Card>
);
