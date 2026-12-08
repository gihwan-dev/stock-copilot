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
import type { Result, UiText } from "../../../shared/lib";
import { statusText } from "../messages";
import { useStatus, type StatusRefetchPhase } from "../model/status";
import { DataStatusCard } from "./DataStatusCard";
import { SourcesCard } from "./SourcesCard";
import {
  OrderReconciliationCard,
  ParseDropsCard,
  RecordsCard,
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
      <TimestampText
        value={props.view.aiLimit.resumesAt}
        variant="body-sm"
        freshness="record"
      />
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

const AiCard = (props: {
  readonly view: StatusView;
  readonly refetchPhase: StatusRefetchPhase;
}): ReactElement => (
  <Card
    title={statusText("aiSection", "ko")}
    meta={
      props.view.checkedAt === undefined ? undefined : (
        <TimestampText value={props.view.checkedAt} freshness="record" />
      )
    }
    activity={{
      phase: props.refetchPhase,
      label: statusText("refreshing", "ko"),
    }}
  >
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
  readonly refetchPhase: StatusRefetchPhase;
  readonly loadData: LoadData;
  readonly jobs: JobRunClient;
}): ReactElement => (
  <Stack gap="space-4">
    <Text variant="body-sm" tone="ink-muted">
      {statusText("intro", "ko")}
    </Text>
    <DataStatusCard load={props.loadData} jobs={props.jobs} />
    <OrderReconciliationCard reconciliation={props.view.orderReconciliation} />
    <AiCard view={props.view} refetchPhase={props.refetchPhase} />
    <UsageCard usage={props.view.aiUsage} />
    <SourcesCard
      sources={props.view.sources}
      checkedAt={props.view.checkedAt}
      refetchPhase={props.refetchPhase}
    />
    <ParseDropsCard
      parseDrops={props.view.parseDrops ?? []}
      totalDropped={props.view.parseDropsTotal}
    />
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
          refetchPhase={status.phase}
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
    title={statusText("title", "ko")}
    headerOverlay={props.headerOverlay}
    actions={{
      label: statusText("backToSettings", "ko"),
      onPress: props.onBack,
    }}
  >
    <StatusBody load={props.load} loadData={props.loadData} jobs={props.jobs} />
  </Page>
);
