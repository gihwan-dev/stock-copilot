import type { ReactElement } from "react";
import {
  Button,
  CandleChart,
  Card,
  DataText,
  EmptyState,
  Inline,
  Money,
  Percent,
  Quantity,
  Skeleton,
  Stack,
  Text,
  TimestampText,
  type CandlePoint,
} from "../../../shared/ds";
import type {
  EstimateRunClient,
  InstrumentDetailView,
  ScreenSources,
} from "../../../shared/ipc";
import type { EntityId } from "../../../shared/lib";
import { useCanvasChartTheme, useColorScheme } from "../../../shared/platform";
import { instrumentsText } from "../messages";
import { useEstimateRuns } from "../model/estimate-runs";
import {
  useInstrumentDetail,
  useWatchlistActions,
  type InstrumentsRefetchPhase,
} from "../model/instruments";
import { EstimateRun } from "./EstimateRun";
import { DetailLine as Line } from "./DetailLine";
import { HoldingStop } from "./HoldingStop";
import { RecentNews } from "./RecentNews";
import { ThesisNotes } from "./ThesisNotes";

type DetailSources = Pick<
  ScreenSources,
  "instrumentDetail" | "thesis" | "addWatchlist" | "removeWatchlist"
>;

const Chart = (props: {
  readonly view: InstrumentDetailView;
}): ReactElement => {
  const scheme = useColorScheme();
  const palette = useCanvasChartTheme(scheme);
  const points: readonly CandlePoint[] = props.view.candles;
  return (
    <Card title={instrumentsText("chartTitle", "ko")}>
      {palette === undefined ? (
        <CandleChart
          data={points}
          label={instrumentsText("chartLabel", "ko")}
          empty={instrumentsText("chartEmpty", "ko")}
          theme={scheme}
        />
      ) : (
        <CandleChart
          data={points}
          label={instrumentsText("chartLabel", "ko")}
          empty={instrumentsText("chartEmpty", "ko")}
          theme={scheme}
          palette={palette}
        />
      )}
    </Card>
  );
};

const Holding = (props: {
  readonly view: InstrumentDetailView;
}): ReactElement => (
  <Card title={instrumentsText("holdingTitle", "ko")}>
    {props.view.holding === undefined ? (
      <Text variant="body-sm">{instrumentsText("holdingNone", "ko")}</Text>
    ) : (
      <Stack gap="space-1">
        <Line label={instrumentsText("quantity", "ko")}>
          <Quantity value={props.view.holding.quantity} />
        </Line>
        <Line label={instrumentsText("value", "ko")}>
          <Money value={props.view.holding.value} />
        </Line>
        <Line label={instrumentsText("profit", "ko")}>
          <Inline gap="space-2" align="center">
            <Money value={props.view.holding.profit} />
            <Percent value={props.view.holding.profitRate} />
          </Inline>
        </Line>
        <HoldingStop stop={props.view.holding.stop} />
      </Stack>
    )}
  </Card>
);

const Estimate = (props: {
  readonly instrument: EntityId;
  readonly estimates: EstimateRunClient;
}): ReactElement => {
  const runs = useEstimateRuns(props.estimates);
  return (
    <EstimateRun
      phase={runs.phaseOf(props.instrument)}
      manualRun={runs.manualRun}
      onRun={(): void => {
        runs.run(props.instrument);
      }}
      onCancel={(): void => {
        runs.cancel(props.instrument);
      }}
    />
  );
};

const QuoteCard = (props: {
  readonly view: InstrumentDetailView;
  readonly refetchPhase: InstrumentsRefetchPhase;
  readonly onClose: () => void;
}): ReactElement => (
  <Card
    title={instrumentsText("quoteTitle", "ko")}
    meta={<TimestampText value={props.view.quotedAt} />}
    activity={{
      phase: props.refetchPhase,
      label: instrumentsText("refreshing", "ko"),
    }}
    actions={{
      label: instrumentsText("close", "ko"),
      onPress: props.onClose,
    }}
  >
    <Stack gap="space-1">
      <Inline gap="space-2" align="center" wrap="wrap">
        <DataText value={props.view.name} />
        <DataText value={props.view.ticker} variant="code" />
      </Inline>
      <Line label={instrumentsText("price", "ko")}>
        <Money value={props.view.price} />
      </Line>
      <Line label={instrumentsText("today", "ko")}>
        {props.view.todayRate === undefined ? (
          <Text variant="caption" tone="ink-muted">
            {instrumentsText("todayUnknown", "ko")}
          </Text>
        ) : (
          <Percent
            value={props.view.todayRate}
            direction={props.view.direction}
          />
        )}
      </Line>
      <Line label={instrumentsText("quotedAt", "ko")}>
        <TimestampText value={props.view.quotedAt} variant="caption" />
      </Line>
    </Stack>
  </Card>
);

const Ready = (props: {
  readonly view: InstrumentDetailView;
  readonly sources: DetailSources;
  readonly estimates: EstimateRunClient;
  readonly refetchPhase: InstrumentsRefetchPhase;
  readonly onClose: () => void;
}): ReactElement => {
  const actions = useWatchlistActions(props.sources);
  return (
    <Stack gap="space-4">
      <QuoteCard
        view={props.view}
        refetchPhase={props.refetchPhase}
        onClose={props.onClose}
      />
      <Estimate instrument={props.view.id} estimates={props.estimates} />
      <Chart view={props.view} />
      <Holding view={props.view} />
      <RecentNews news={props.view.news ?? []} />
      <ThesisNotes load={props.sources.thesis} instrument={props.view.id} />
      <Button
        variant="ghost"
        onClick={(): void => {
          actions.remove(props.view.id);
        }}
      >
        {instrumentsText("removeAction", "ko")}
      </Button>
    </Stack>
  );
};

export const InstrumentDetail = (props: {
  readonly sources: DetailSources;
  readonly estimates: EstimateRunClient;
  readonly instrument: EntityId;
  readonly onClose: () => void;
}): ReactElement => {
  const detail = useInstrumentDetail(
    props.sources.instrumentDetail,
    props.instrument,
  );
  const close = {
    label: instrumentsText("close", "ko"),
    onPress: props.onClose,
  };
  switch (detail.view.status) {
    case "loading":
      return (
        <Card title={instrumentsText("detailLoading", "ko")} actions={close}>
          <Skeleton variant="text" lines={3} />
        </Card>
      );
    case "empty":
      return (
        <EmptyState
          title={instrumentsText("detailEmpty", "ko")}
          action={close}
        />
      );
    case "error":
      return (
        <EmptyState
          title={instrumentsText("detailError", "ko")}
          action={{
            label: instrumentsText("retry", "ko"),
            onPress: detail.retry,
          }}
        />
      );
    case "ready":
      return (
        <Ready
          view={detail.view.data}
          sources={props.sources}
          estimates={props.estimates}
          refetchPhase={detail.phase}
          onClose={props.onClose}
        />
      );
  }
};
