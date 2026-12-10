import type { ReactElement } from "react";
import {
  Card,
  EmptyState,
  Skeleton,
  StatusBar,
  Page,
} from "../../../shared/ds";
import type {
  CommandFailureReason,
  IpcFailure,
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
  useHoldingStops,
  useHoldingStopsPhase,
  usePortfolio,
  useAllocation,
} from "../model/portfolio";
import { AllocationSection } from "./AllocationSection";
import { HoldingsCard } from "./HoldingsCard";
import { SummaryCard } from "./SummaryCards";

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

const allocationLoading = (
  allocation: ReturnType<typeof useAllocation>,
): DockWidgetSlot["loading"] => {
  const sectorPending =
    allocation.view.status === "ready" &&
    allocation.view.data.sectorRefresh === "pending";
  return {
    phase: sectorPending ? "fetching" : allocation.phase,
    label: portfolioText(
      sectorPending ? "sectorPendingShort" : "refreshing",
      "ko",
    ),
  };
};

const useAccountSections = (
  portfolio: ReturnType<typeof usePortfolio>,
  props: Props,
): Readonly<
  Record<"overview" | "positions" | "allocation", DockWidgetSlot>
> => {
  const view = portfolio.view;
  const availability = view.status === "ready" ? "enabled" : "waiting";
  const stops = useHoldingStops(props.sources.holdingStops, availability);
  const stopsPhase = useHoldingStopsPhase();
  const allocation = useAllocation(props.sources.allocation, availability);
  const loading = {
    phase: portfolio.phase,
    label: portfolioText("refreshing", "ko"),
  };
  if (view.status !== "ready") {
    const notice = { content: <AccountNotice state={view} />, loading };
    return { overview: notice, positions: notice, allocation: notice };
  }
  return {
    overview: { content: <SummaryCard view={view.data} />, loading },
    positions: {
      content: (
        <HoldingsCard
          holdings={view.data.holdings}
          stops={stops}
          recordedAt={view.data.recordedAt}
          onOpenInstrument={props.onOpenInstrument}
          onOpenTransactions={props.onOpenTransactions}
        />
      ),
      loading: {
        phase: stopsPhase === "fetching" ? stopsPhase : portfolio.phase,
        label: portfolioText(
          stopsPhase === "fetching" && portfolio.phase === "idle"
            ? "refreshingStops"
            : "refreshing",
          "ko",
        ),
      },
    },
    allocation: {
      content: (
        <AllocationSection view={allocation.view} retry={portfolio.retry} />
      ),
      loading: allocationLoading(allocation),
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
