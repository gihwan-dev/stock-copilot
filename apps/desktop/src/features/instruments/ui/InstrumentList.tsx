import { memo, useState, type ReactElement } from "react";
import {
  Badge,
  Button,
  DataText,
  EmptyState,
  IconButton,
  Inline,
  Percent,
  Skeleton,
  Stack,
  Text,
  TextField,
  TimestampText,
} from "../../../shared/ds";
import type {
  EstimateRunClient,
  InstrumentListRow,
  ScreenSources,
} from "../../../shared/ipc";
import {
  emptyInputValue,
  type EntityId,
  type InputValue,
  type Timestamp,
} from "../../../shared/lib";
import { instrumentsText } from "../messages";
import { useEstimateRuns, type EstimatePhase } from "../model/estimate-runs";
import {
  useInstrumentList,
  useWatchlistActions,
  type InstrumentsRefetchPhase,
  type WatchlistNotice,
} from "../model/instruments";
import { RowActivity } from "./EstimateRun";
import { InstrumentListMeta } from "./InstrumentListMeta";

type ListSources = Pick<
  ScreenSources,
  "instruments" | "addWatchlist" | "removeWatchlist"
>;

const Row = (props: {
  readonly row: InstrumentListRow;
  readonly phase: EstimatePhase;
  readonly onSelect: (id: EntityId) => void;
}): ReactElement => (
  <Inline gap="space-2" align="center" justify="between" wrap="nowrap">
    <Stack gap="space-1">
      <Inline gap="space-2" align="center" wrap="wrap">
        <DataText value={props.row.name} variant="body-sm" />
        <Badge>
          {instrumentsText(
            props.row.origin === "holding" ? "holding" : "watchlist",
            "ko",
          )}
        </Badge>
        <RowActivity phase={props.phase} />
      </Inline>
      <Inline gap="space-2" align="center" wrap="wrap">
        {props.row.todayRate === undefined ? (
          <Text variant="caption" tone="ink-muted">
            {instrumentsText("todayUnknown", "ko")}
          </Text>
        ) : (
          <Percent
            value={props.row.todayRate}
            direction={props.row.direction}
          />
        )}
        {props.row.quotedAt === undefined ? (
          []
        ) : (
          <TimestampText value={props.row.quotedAt} variant="caption" />
        )}
      </Inline>
    </Stack>
    <IconButton
      icon="chevron-right"
      label={instrumentsText("open", "ko")}
      size="control-height-sm"
      onClick={(): void => {
        props.onSelect(props.row.id);
      }}
    />
  </Inline>
);

const Notice = (props: { readonly notice: WatchlistNotice }): ReactElement => {
  switch (props.notice.kind) {
    case "idle":
      return <Stack gap="space-1">{[]}</Stack>;
    case "invalid":
      return (
        <Text variant="caption" tone="alert">
          {instrumentsText("addInvalid", "ko")}
        </Text>
      );
    case "failed":
      return (
        <Text variant="caption" tone="alert">
          {instrumentsText("addFailed", "ko")}
        </Text>
      );
    case "rejected":
      return <DataText value={props.notice.reason} variant="caption" />;
  }
};

const AddForm = (props: { readonly sources: ListSources }): ReactElement => {
  const [value, setValue] = useState<InputValue>(emptyInputValue);
  const actions = useWatchlistActions(props.sources);
  return (
    <Stack gap="space-2">
      <TextField
        label={instrumentsText("addLabel", "ko")}
        value={value}
        onChange={setValue}
      />
      <Button
        size="control-height-sm"
        disabled={value === emptyInputValue ? "disabled" : "enabled"}
        onClick={(): void => {
          actions.add(value);
        }}
      >
        {instrumentsText("addAction", "ko")}
      </Button>
      <Notice notice={actions.notice} />
    </Stack>
  );
};

const ReadyRows = (props: {
  readonly asOf: Timestamp | undefined;
  readonly rows: readonly InstrumentListRow[];
  readonly phase: InstrumentsRefetchPhase;
  readonly runs: ReturnType<typeof useEstimateRuns>;
  readonly onSelect: (id: EntityId) => void;
}): ReactElement => {
  const stampedAt =
    props.asOf ??
    props.rows.find((row) => row.quotedAt !== undefined)?.quotedAt;
  return (
    <Stack gap="space-3">
      {stampedAt === undefined && props.phase === "idle" ? (
        []
      ) : (
        <InstrumentListMeta asOf={stampedAt} phase={props.phase} />
      )}
      {props.rows.map((row): ReactElement => (
        <Row
          key={row.id}
          row={row}
          phase={props.runs.phaseOf(row.id)}
          onSelect={props.onSelect}
        />
      ))}
    </Stack>
  );
};

const ListBody = (props: {
  readonly sources: ListSources;
  readonly estimates: EstimateRunClient;
  readonly onSelect: (id: EntityId) => void;
}): ReactElement => {
  const list = useInstrumentList(props.sources.instruments);
  const runs = useEstimateRuns(props.estimates);
  switch (list.view.status) {
    case "loading":
      return <Skeleton variant="text" lines={3} />;
    case "empty":
      return (
        <Text variant="caption" tone="ink-muted">
          {instrumentsText("listEmpty", "ko")}
        </Text>
      );
    case "error":
      return (
        <EmptyState
          title={instrumentsText("listError", "ko")}
          action={{
            label: instrumentsText("retry", "ko"),
            onPress: list.retry,
          }}
        />
      );
    case "ready":
      return (
        <ReadyRows
          asOf={list.view.data.asOf}
          rows={list.view.data.rows}
          phase={list.phase}
          runs={runs}
          onSelect={props.onSelect}
        />
      );
  }
};

const List = (props: {
  readonly sources: ListSources;
  readonly estimates: EstimateRunClient;
  readonly onSelect: (id: EntityId) => void;
}): ReactElement => (
  <Stack gap="space-4">
    <ListBody
      sources={props.sources}
      estimates={props.estimates}
      onSelect={props.onSelect}
    />
    <AddForm sources={props.sources} />
  </Stack>
);

const MemoizedList = memo(List);

export const InstrumentList: typeof List = (props) => (
  <MemoizedList
    sources={props.sources}
    estimates={props.estimates}
    onSelect={props.onSelect}
  />
);
