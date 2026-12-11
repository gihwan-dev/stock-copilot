import type { ReactElement } from "react";
import {
  Card,
  EmptyState,
  Skeleton,
  StatusBar,
  Page,
  TimestampText,
} from "../../../shared/ds";
import type {
  CommandFailureReason,
  IpcFailure,
  PortfolioView,
  ScreenSources,
} from "../../../shared/ipc";
import {
  text,
  type EntityId,
  type DockWidgetSlot,
  type UiText,
} from "../../../shared/lib";
import { portfolioText, type PortfolioMessageKey } from "../messages";
import {
  useAllocation,
  useAllocationActivity,
  useHoldingStops,
  useHoldingStopsPhase,
  usePortfolio,
  type AllocationActivity,
} from "../model/portfolio";
import { AllocationSection } from "./AllocationSection";
import { HoldingsCard } from "./HoldingsCard";
import { AllocationStamp, EmptyStamp, PositionsStamp } from "./frame-stamps";
import { SummaryCard } from "./SummaryCards";
import { useOverviewLoading } from "./overview-loading";

const reasonBodies = {
  network: "errorNetworkBody",
  "server-busy": "errorServerBusyBody",
  "response-mismatch": "errorResponseMismatchBody",
  rejected: "errorRejectedBody",
  "instruments-not-ready": "errorInstrumentsBody",
  "access-denied": "errorAccessBody",
  unknown: "errorUnknownBody",
} as const satisfies Readonly<
  Record<CommandFailureReason, PortfolioMessageKey>
>;

const reasonBody = (
  reason: CommandFailureReason | null | undefined,
): PortfolioMessageKey =>
  reason === null || reason === undefined
    ? "errorUnknownBody"
    : reasonBodies[reason];

const failureBody = (failure: IpcFailure): PortfolioMessageKey => {
  switch (failure.kind) {
    case "command":
      return failure.error.kind === "user-fixable"
        ? "errorAccessBody"
        : reasonBody(failure.error.reason);
    case "framework":
    case "invalid-response":
    case "timeout":
      return "errorUnknownBody";
  }
};

type HeaderOverlay = {
  readonly label: UiText;
  readonly icon?: "plug" | "refresh-cw" | "clock" | "circle-alert" | undefined;
  readonly trigger: ReactElement;
  readonly content: ReactElement;
  readonly visibility: "open" | "closed";
  readonly onChange: (value: "open" | "closed") => void;
};

type Props = {
  readonly sources: Pick<
    ScreenSources,
    "portfolio" | "allocation" | "holdingStops"
  >;
  readonly headerOverlay?: HeaderOverlay | undefined;
  readonly onOpenInstrument: (symbol: EntityId) => void;
  readonly onOpenTransactions: () => void;
  readonly reports: Readonly<
    Record<"holdings" | "candidates" | "economy", DockWidgetSlot>
  >;
  readonly briefing: DockWidgetSlot;
  readonly signals: DockWidgetSlot;
  readonly startup: ReactElement | undefined;
};

const AccountNotice = (props: {
  readonly state: Exclude<
    ReturnType<typeof usePortfolio>["view"],
    { status: "ready" }
  >;
}): ReactElement => {
  switch (props.state.status) {
    case "loading":
      return (
        <Card title={portfolioText("loadingTitle", "ko")}>
          <Skeleton variant="text" lines={3} />
        </Card>
      );
    case "empty":
      return (
        <EmptyState title={text("app.readySummary", "ko")}>
          {portfolioText("emptyBody", "ko")}
        </EmptyState>
      );
    case "error":
      return (
        <EmptyState title={portfolioText("errorTitle", "ko")}>
          {portfolioText(failureBody(props.state.failure), "ko")}
        </EmptyState>
      );
  }
};

const Positions = (props: {
  readonly view: PortfolioView;
  readonly load: ScreenSources["holdingStops"];
  readonly onOpenInstrument: (symbol: EntityId) => void;
  readonly onOpenTransactions: () => void;
}): ReactElement => (
  <HoldingsCard
    holdings={props.view.holdings}
    stops={useHoldingStops(props.load)}
    recordedAt={props.view.recordedAt}
    onOpenInstrument={props.onOpenInstrument}
    onOpenTransactions={props.onOpenTransactions}
  />
);

const Allocation = (props: {
  readonly load: ScreenSources["allocation"];
  readonly retry: () => void;
}): ReactElement => (
  <AllocationSection view={useAllocation(props.load)} retry={props.retry} />
);

const allocationLabels = {
  idle: "refreshingAllocation",
  fetching: "refreshingAllocation",
  "sector-pending": "sectorPendingShort",
} as const satisfies Readonly<Record<AllocationActivity, PortfolioMessageKey>>;

const useAccountSections = (
  portfolio: ReturnType<typeof usePortfolio>,
  props: Props,
): Readonly<
  Record<"overview" | "positions" | "allocation", DockWidgetSlot>
> => {
  const view = portfolio.view;
  const stopsPhase = useHoldingStopsPhase();
  const allocation = useAllocationActivity(props.sources.allocation);
  const overview = useOverviewLoading(portfolio.phase);
  const loading: DockWidgetSlot["loading"] = {
    phase: portfolio.phase,
    label: portfolioText("refreshingAccount", "ko"),
  };
  if (view.status !== "ready") {
    const notice = {
      content: <AccountNotice state={view} />,
      loading,
      meta: <EmptyStamp />,
    };
    return { overview: notice, positions: notice, allocation: notice };
  }
  const stopsOnly = stopsPhase === "fetching" && portfolio.phase === "idle";
  return {
    overview: {
      content: <SummaryCard view={view.data} />,
      loading: overview,
      meta: <TimestampText value={view.data.recordedAt} />,
    },
    positions: {
      content: (
        <Positions
          view={view.data}
          load={props.sources.holdingStops}
          onOpenInstrument={props.onOpenInstrument}
          onOpenTransactions={props.onOpenTransactions}
        />
      ),
      meta: (
        <PositionsStamp view={view.data} load={props.sources.holdingStops} />
      ),
      loading: stopsOnly
        ? {
            phase: "fetching",
            label: portfolioText("refreshingStops", "ko"),
          }
        : loading,
    },
    allocation: {
      content: (
        <Allocation load={props.sources.allocation} retry={portfolio.retry} />
      ),
      meta: <AllocationStamp load={props.sources.allocation} />,
      loading: {
        phase: allocation === "idle" ? "idle" : "fetching",
        label: portfolioText(allocationLabels[allocation], "ko"),
      },
    },
  };
};

export const PortfolioOverview = (props: Props): ReactElement => {
  const portfolio = usePortfolio(
    props.sources.portfolio,
    props.startup === undefined ? "enabled" : "waiting",
  );
  const view = portfolio.view;
  const sections = useAccountSections(portfolio, props);
  if (props.startup !== undefined)
    return (
      <Page
        title={text("app.homeTitle", "ko")}
        headerOverlay={props.headerOverlay}
      >
        {props.startup}
      </Page>
    );
  return (
    <Page
      layout="workspace"
      headerOverlay={props.headerOverlay}
      actions={
        view.status === "error"
          ? { label: portfolioText("retry", "ko"), onPress: portfolio.retry }
          : undefined
      }
      title={text("app.homeTitle", "ko")}
      widgets={{
        ...sections,
        ...props.reports,
        briefing: props.briefing,
        signals: props.signals,
      }}
    >
      {view.status === "ready" && view.data.connection === "stored" ? (
        <StatusBar tone="info">{portfolioText("storedNotice", "ko")}</StatusBar>
      ) : undefined}
    </Page>
  );
};
