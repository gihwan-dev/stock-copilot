import type { ReactElement } from "react";
import {
  Card,
  DataText,
  EmptyState,
  Inline,
  Page,
  Skeleton,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type {
  DataStatusView,
  IpcFailure,
  JobRunClient,
  ScreenSources,
  StatusView,
} from "../../../shared/ipc";
import type { Result } from "../../../shared/lib";
import { statusText } from "../messages";
import { useStatus } from "../model/status";
import { DataStatusCard } from "./DataStatusCard";
import {
  OrderReconciliationCard,
  RecordsCard,
  SourcesCard,
  UsageCard,
} from "./StatusTables";

type LoadData = () => Promise<Result<DataStatusView, IpcFailure>>;

const RuntimeLine = (props: { readonly view: StatusView }): ReactElement =>
  props.view.aiRuntime.kind === "ready" ? (
    <Text variant="body-sm">{statusText("runtimeReady", "ko")}</Text>
  ) : (
    <Inline gap="space-2" align="center" wrap="wrap">
      <Text variant="body-sm">{statusText("runtimeUnavailable", "ko")}</Text>
      <DataText value={props.view.aiRuntime.reason} variant="body-sm" />
    </Inline>
  );

const LimitLine = (props: { readonly view: StatusView }): ReactElement =>
  props.view.aiLimit.kind === "available" ? (
    <Text variant="body-sm">{statusText("limitAvailable", "ko")}</Text>
  ) : (
    <Inline gap="space-2" align="center" wrap="wrap">
      <Text variant="body-sm">{statusText("limitWaiting", "ko")}</Text>
      <TimestampText value={props.view.aiLimit.resumesAt} variant="body-sm" />
    </Inline>
  );

const webModelLines = {
  blocked: "webModelBlocked",
  retrying: "webModelRetrying",
} as const;

const WebModelLine = (props: {
  readonly view: StatusView;
}): ReactElement | null =>
  props.view.webModel === undefined ? null : (
    <Stack gap="space-1">
      <Text variant="caption" tone="ink-muted">
        {statusText("webModelTitle", "ko")}
      </Text>
      <Text variant="body-sm">
        {statusText(webModelLines[props.view.webModel.kind], "ko")}
      </Text>
    </Stack>
  );

const AiCard = (props: { readonly view: StatusView }): ReactElement => (
  <Card title={statusText("aiSection", "ko")}>
    <Stack gap="space-3">
      <Stack gap="space-1">
        <Text variant="caption" tone="ink-muted">
          {statusText("runtimeTitle", "ko")}
        </Text>
        <RuntimeLine view={props.view} />
      </Stack>
      <WebModelLine view={props.view} />
      <Stack gap="space-1">
        <Text variant="caption" tone="ink-muted">
          {statusText("limitTitle", "ko")}
        </Text>
        <LimitLine view={props.view} />
      </Stack>
    </Stack>
  </Card>
);

const StatusReady = (props: {
  readonly view: StatusView;
  readonly loadData: LoadData;
  readonly jobs: JobRunClient;
}): ReactElement => (
  <Stack gap="space-4">
    <Text variant="body-sm" tone="ink-muted">
      {statusText("intro", "ko")}
    </Text>
    <DataStatusCard load={props.loadData} jobs={props.jobs} />
    <OrderReconciliationCard reconciliation={props.view.orderReconciliation} />
    <AiCard view={props.view} />
    <UsageCard usage={props.view.aiUsage} />
    <SourcesCard sources={props.view.sources} />
    <RecordsCard records={props.view.records} />
  </Stack>
);

const StatusBody = (props: {
  readonly load: ScreenSources["status"];
  readonly loadData: LoadData;
  readonly jobs: JobRunClient;
}): ReactElement => {
  const status = useStatus(props.load);
  switch (status.view.status) {
    case "loading":
      return (
        <Card title={statusText("loadingTitle", "ko")}>
          <Skeleton variant="text" lines={3} />
        </Card>
      );
    case "empty":
      return (
        <EmptyState title={statusText("emptyTitle", "ko")}>
          {statusText("emptyBody", "ko")}
        </EmptyState>
      );
    case "error":
      return (
        <EmptyState
          title={statusText("errorTitle", "ko")}
          action={{ label: statusText("retry", "ko"), onPress: status.retry }}
        />
      );
    case "ready":
      return (
        <StatusReady
          view={status.view.data}
          loadData={props.loadData}
          jobs={props.jobs}
        />
      );
  }
};

export const StatusScreen = (props: {
  readonly load: ScreenSources["status"];
  readonly loadData: LoadData;
  readonly jobs: JobRunClient;
  readonly onBack: () => void;
}): ReactElement => (
  <Page
    title={statusText("title", "ko")}
    actions={{
      label: statusText("backToSettings", "ko"),
      onPress: props.onBack,
    }}
  >
    <StatusBody load={props.load} loadData={props.loadData} jobs={props.jobs} />
  </Page>
);
